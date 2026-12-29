#![windows_subsystem = "windows"]

mod audio;
mod config;
mod icons;
mod render;
mod server;
mod sound;
mod tracker;

use config::{ensure_start_menu_shortcut, set_autostart, Config};
use render::{
    hit_test, quit_hit_test, render_card, render_quit_card, render_tray_icon_bgra,
    to_bgra_with_opacity, Fonts, HitZone, QuitHit, UiState, QUIT_CARD_H, QUIT_CARD_W, WIN_H, WIN_W,
};
use server::{start_server, ConfigJson, DashboardAction, SharedState, StatusSnapshot};
use sound::play_soft_chime;
use tracker::{today_date, Tracker};

use std::cell::RefCell;
use std::env;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION,
    DIB_RGB_COLORS,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
    KillTimer, LoadCursorW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetCursor, SetForegroundWindow, SetLayeredWindowAttributes, SetTimer, SetWindowPos, ShowWindow,
    TrackPopupMenu, TranslateMessage, UpdateLayeredWindow, CS_HREDRAW, CS_VREDRAW, HICON,
    HWND_BROADCAST, HWND_TOPMOST, ICONINFO, IDC_ARROW, IDC_HAND, LWA_ALPHA, MF_CHECKED, MF_GRAYED,
    MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, SM_CXSCREEN, SM_CYSCREEN, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE, TPM_BOTTOMALIGN, TPM_LEFTALIGN, ULW_ALPHA,
    WM_APP, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP,
    WM_TIMER, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
};

const SNOOZE_DURATION: Duration = Duration::from_secs(5 * 60);

const TIMER_TICK_ID: usize = 1;
const WM_TRAY: u32 = WM_APP + 10;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_CLOSE: u32 = 0x0010;
const WM_ENDSESSION: u32 = 0x0016;
const MA_NOACTIVATE: isize = 3;

const CMD_OPEN_DASHBOARD: usize = 1000;
const CMD_TRIGGER_NOW: usize = 1001;
const CMD_SNOOZE: usize = 1002;
const CMD_TOGGLE_PAUSE: usize = 1003;
const CMD_RESET: usize = 1004;
const CMD_TOGGLE_SOUND: usize = 1005;
const CMD_TOGGLE_AUTOSTART: usize = 1006;
const CMD_TOGGLE_IDLE: usize = 1007;
const CMD_QUIT: usize = 1009;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AppMode {
    Working,
    WaitingForClick,
    Resting,
}

struct AppState {
    hwnd: HWND,
    fonts: Fonts,
    scale: f32,
    mode: AppMode,
    paused: bool,
    idle: bool,
    work_remaining: Duration,
    rest_started_at: Option<Instant>,
    last_tick: Instant,
    last_sec_accum: Duration,
    opacity: f32,
    target_opacity: f32,
    hover: HitZone,
    tracking_leave: bool,
    visible: bool,
    config: Config,
    tracker: Tracker,
    shared: Arc<Mutex<SharedState>>,
    port: u16,
    tray_icon: HICON,
    tray_added: bool,
    quit_dim_hwnd: HWND,
    quit_card_hwnd: HWND,
    quit_hover: QuitHit,
    quit_visible: bool,
}

impl AppState {
    fn work_duration(&self) -> Duration {
        Duration::from_secs((self.config.work_minutes.max(1) as u64) * 60)
    }
    fn rest_duration(&self) -> Duration {
        Duration::from_secs(self.config.rest_seconds.max(5) as u64)
    }
}

static SHOW_DASH_MSG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<AppState>> = const { RefCell::new(None) };
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn save_pixmap_png(pm: &tiny_skia::Pixmap, path: &str) {
    let file = std::fs::File::create(path).expect("create preview file");
    let w = std::io::BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, pm.width(), pm.height());
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("write png header");
    let mut straight = Vec::with_capacity(pm.data().len());
    for px in pm.data().chunks_exact(4) {
        let a = px[3];
        if a == 0 {
            straight.extend_from_slice(&[0, 0, 0, 0]);
        } else {
            let af = a as f32 / 255.0;
            straight.push(((px[0] as f32 / af).clamp(0.0, 255.0)) as u8);
            straight.push(((px[1] as f32 / af).clamp(0.0, 255.0)) as u8);
            straight.push(((px[2] as f32 / af).clamp(0.0, 255.0)) as u8);
            straight.push(a);
        }
    }
    writer.write_image_data(&straight).expect("write png data");
}

fn open_dashboard_window(port: u16) {
    let url = format!("http://127.0.0.1:{}", port);
    let candidates = [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
    ];
    for bin in candidates {
        if Path::new(bin).exists() {
            let _ = Command::new(bin)
                .arg(format!("--app={}", url))
                .arg("--window-size=1220,780")
                .spawn();
            return;
        }
    }
    let _ = Command::new("cmd").args(["/C", "start", "", &url]).spawn();
}

fn create_tray_hicon() -> HICON {
    unsafe {
        let bgra = render_tray_icon_bgra();
        let hdc = GetDC(std::ptr::null_mut());
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 32,
                biHeight: -32,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed()],
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbm_color =
            CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if !hbm_color.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len());
        }
        ReleaseDC(std::ptr::null_mut(), hdc);
        let mask_bytes = vec![0u8; 32 * 4];
        let hbm_mask = CreateBitmap(32, 32, 1, 1, mask_bytes.as_ptr() as *const _);
        let mut ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&mut ii);
        if !hbm_color.is_null() {
            DeleteObject(hbm_color);
        }
        if !hbm_mask.is_null() {
            DeleteObject(hbm_mask);
        }
        hicon
    }
}

fn update_tray_tooltip(state: &AppState) {
    if !state.tray_added {
        return;
    }
    let tip_text = match state.mode {
        AppMode::WaitingForClick => "Look Away · Break due — click card".to_string(),
        AppMode::Resting => "Look Away · Resting eyes...".to_string(),
        AppMode::Working => {
            if state.paused {
                "Look Away · Paused".to_string()
            } else {
                let s = state.work_remaining.as_secs();
                format!("Look Away · Next break in {:02}:{:02}", s / 60, s % 60)
            }
        }
    };
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = state.hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_TIP;
        let w = to_wide(&tip_text);
        let copy_len = w.len().min(nid.szTip.len() - 1);
        nid.szTip[..copy_len].copy_from_slice(&w[..copy_len]);
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn sync_shared(state: &AppState) {
    if let Ok(mut g) = state.shared.lock() {
        let (mode_s, left) = match state.mode {
            AppMode::Working => ("working", state.work_remaining.as_secs() as u32),
            AppMode::WaitingForClick => ("waiting", state.rest_duration().as_secs() as u32),
            AppMode::Resting => {
                let elapsed = state.rest_started_at.map(|i| i.elapsed()).unwrap_or_default();
                let rem = state.rest_duration().saturating_sub(elapsed).as_secs_f32().ceil() as u32;
                ("resting", rem)
            }
        };
        g.status = StatusSnapshot {
            today: today_date(),
            mode: mode_s.to_string(),
            paused: state.paused,
            idle: state.idle,
            timer_seconds_left: left,
            playing_bg_now: state.tracker.playing_bg_now.clone(),
            config: ConfigJson::from(&state.config),
        };
        g.today_log = state.tracker.today.clone();
    }
}

fn push_frame(state: &AppState) {
    let rest_dur = state.rest_duration();
    let ui_state = match state.mode {
        AppMode::Resting => {
            let elapsed = state.rest_started_at.map(|i| i.elapsed()).unwrap_or_default();
            let rem = rest_dur.saturating_sub(elapsed).as_millis() as u32;
            UiState::Resting {
                remaining_ms: rem,
                total_ms: rest_dur.as_millis() as u32,
            }
        }
        _ => UiState::WaitingForClick,
    };

    let pm = render_card(
        &state.fonts,
        ui_state,
        state.hover,
        rest_dur.as_secs() as u32,
        state.scale,
    );
    let bgra = to_bgra_with_opacity(&pm, state.opacity);
    let w = pm.width() as i32;
    let h = pm.height() as i32;

    unsafe {
        let screen_dc = GetDC(std::ptr::null_mut());
        let mem_dc = CreateCompatibleDC(screen_dc);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed()],
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbm =
            CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if !hbm.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len());
            let old = SelectObject(mem_dc, hbm);

            let margin = (4.0 * state.scale).round() as i32;
            let dst_pos = POINT { x: margin, y: margin };
            let size = SIZE { cx: w, cy: h };
            let src_pos = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            UpdateLayeredWindow(
                state.hwnd,
                screen_dc,
                &dst_pos,
                &size,
                mem_dc,
                &src_pos,
                0 as COLORREF,
                &blend,
                ULW_ALPHA,
            );

            SetWindowPos(
                state.hwnd,
                HWND_TOPMOST,
                margin,
                margin,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );

            SelectObject(mem_dc, old);
            DeleteObject(hbm);
        }
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);
    }
}

fn show_overlay(state: &mut AppState) {
    state.mode = AppMode::WaitingForClick;
    state.rest_started_at = None;
    state.target_opacity = 1.0;
    state.hover = HitZone::None;
    if !state.visible {
        state.visible = true;
        unsafe { ShowWindow(state.hwnd, SW_SHOWNOACTIVATE) };
    }
    push_frame(state);
    update_tray_tooltip(state);
    sync_shared(state);
}

fn start_resting(state: &mut AppState) {
    state.mode = AppMode::Resting;
    state.rest_started_at = Some(Instant::now());
    state.target_opacity = 1.0;
    state.hover = HitZone::None;
    if !state.visible {
        state.visible = true;
        unsafe { ShowWindow(state.hwnd, SW_SHOWNOACTIVATE) };
    }
    push_frame(state);
    update_tray_tooltip(state);
    sync_shared(state);
}

fn finish_to_working(state: &mut AppState, duration: Duration) {
    state.mode = AppMode::Working;
    state.rest_started_at = None;
    state.work_remaining = duration;
    state.target_opacity = 0.0;
    state.hover = HitZone::None;
    update_tray_tooltip(state);
    sync_shared(state);
}

fn apply_action(state: &mut AppState, action: DashboardAction) {
    match action {
        DashboardAction::TriggerBreak => show_overlay(state),
        DashboardAction::ResetTimer => {
            let dur = state.work_duration();
            finish_to_working(state, dur);
        }
        DashboardAction::Snooze => {
            state.tracker.record_break_snoozed();
            finish_to_working(state, SNOOZE_DURATION);
        }
        DashboardAction::TogglePause => {
            state.paused = !state.paused;
            update_tray_tooltip(state);
            sync_shared(state);
        }
        DashboardAction::ToggleSound => {
            state.config.sound_enabled = !state.config.sound_enabled;
            state.config.save();
            sync_shared(state);
        }
        DashboardAction::ToggleIdle => {
            state.config.idle_pause = !state.config.idle_pause;
            state.config.save();
            sync_shared(state);
        }
        DashboardAction::ToggleAutostart => {
            let next = !state.config.auto_start;
            if set_autostart(next) {
                state.config.auto_start = next;
                state.config.save();
                sync_shared(state);
            }
        }
        DashboardAction::UpdateSettings {
            work_minutes,
            rest_seconds,
            idle_minutes,
            ignored_apps,
        } => {
            let prev_work = state.config.work_minutes;
            state.config.work_minutes = work_minutes.clamp(1, 180);
            state.config.rest_seconds = rest_seconds.clamp(5, 300);
            state.config.idle_minutes = idle_minutes.clamp(1, 30);
            state.config.ignored_apps = ignored_apps;
            state.config.save();
            if state.mode == AppMode::Working && prev_work != state.config.work_minutes {
                state.work_remaining = state.work_duration();
            }
            update_tray_tooltip(state);
            sync_shared(state);
        }
    }
}

fn show_tray_menu(state: &AppState) {
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let status_label = match state.mode {
            AppMode::WaitingForClick => "Status: Look away (waiting)".to_string(),
            AppMode::Resting => "Status: Resting eyes...".to_string(),
            AppMode::Working => {
                if state.paused {
                    "Status: Paused".to_string()
                } else {
                    let s = state.work_remaining.as_secs();
                    format!("Next break in {:02}:{:02}", s / 60, s % 60)
                }
            }
        };
        let s_w = to_wide(&status_label);
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, s_w.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());

        let m_dash = to_wide("Open Wellbeing Dashboard");
        let m_now = to_wide("Take break now");
        let m_snz = to_wide("Snooze 5 minutes");
        let m_pause = to_wide(if state.paused { "Resume timer" } else { "Pause timer" });
        let m_rst = to_wide("Reset timer");
        let m_snd = to_wide("Soft end chime");
        let m_idl = to_wide("Smart idle pause");
        let m_aut = to_wide("Start with Windows");
        let m_q = to_wide("Quit");

        AppendMenuW(menu, MF_STRING, CMD_OPEN_DASHBOARD, m_dash.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, CMD_TRIGGER_NOW, m_now.as_ptr());
        AppendMenuW(menu, MF_STRING, CMD_SNOOZE, m_snz.as_ptr());
        AppendMenuW(menu, MF_STRING, CMD_TOGGLE_PAUSE, m_pause.as_ptr());
        AppendMenuW(menu, MF_STRING, CMD_RESET, m_rst.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(
            menu,
            MF_STRING | if state.config.sound_enabled { MF_CHECKED } else { MF_UNCHECKED },
            CMD_TOGGLE_SOUND,
            m_snd.as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING | if state.config.idle_pause { MF_CHECKED } else { MF_UNCHECKED },
            CMD_TOGGLE_IDLE,
            m_idl.as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING | if state.config.auto_start { MF_CHECKED } else { MF_UNCHECKED },
            CMD_TOGGLE_AUTOSTART,
            m_aut.as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, CMD_QUIT, m_q.as_ptr());

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(state.hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | 0x0100,
            pt.x,
            pt.y,
            0,
            state.hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);

        if cmd != 0 {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        match cmd as usize {
                            CMD_OPEN_DASHBOARD => {
                                st.tracker.record_dashboard_open();
                                sync_shared(st);
                                open_dashboard_window(st.port);
                            }
                            CMD_TRIGGER_NOW => apply_action(st, DashboardAction::TriggerBreak),
                            CMD_SNOOZE => apply_action(st, DashboardAction::Snooze),
                            CMD_TOGGLE_PAUSE => apply_action(st, DashboardAction::TogglePause),
                            CMD_RESET => apply_action(st, DashboardAction::ResetTimer),
                            CMD_TOGGLE_SOUND => apply_action(st, DashboardAction::ToggleSound),
                            CMD_TOGGLE_IDLE => apply_action(st, DashboardAction::ToggleIdle),
                            CMD_TOGGLE_AUTOSTART => apply_action(st, DashboardAction::ToggleAutostart),
                            CMD_QUIT => show_quit_overlay(st),
                            _ => {}
                        }
                    }
                }
            });
        }
    }
}

fn push_quit_frame(state: &AppState) {
    let pm = render_quit_card(&state.fonts, state.quit_hover, state.scale);
    let bgra = to_bgra_with_opacity(&pm, 1.0);
    let w = pm.width() as i32;
    let h = pm.height() as i32;

    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let dst_pos = POINT {
            x: (sw - w) / 2,
            y: (sh - h) / 2,
        };
        let screen_dc = GetDC(std::ptr::null_mut());
        let mem_dc = CreateCompatibleDC(screen_dc);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [std::mem::zeroed()],
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbm =
            CreateDIBSection(screen_dc, &bmi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        if !hbm.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, bgra.len());
            let old = SelectObject(mem_dc, hbm);
            let size = SIZE { cx: w, cy: h };
            let src_pos = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                state.quit_card_hwnd,
                screen_dc,
                &dst_pos,
                &size,
                mem_dc,
                &src_pos,
                0 as COLORREF,
                &blend,
                ULW_ALPHA,
            );
            SelectObject(mem_dc, old);
            DeleteObject(hbm);
        }
        DeleteDC(mem_dc);
        ReleaseDC(std::ptr::null_mut(), screen_dc);
    }
}

fn show_quit_overlay(state: &mut AppState) {
    state.quit_visible = true;
    state.quit_hover = QuitHit::Card;
    push_quit_frame(state);
    unsafe {
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        SetWindowPos(state.quit_dim_hwnd, HWND_TOPMOST, 0, 0, sw, sh, SWP_SHOWWINDOW);
        ShowWindow(state.quit_dim_hwnd, SW_SHOW);
        ShowWindow(state.quit_card_hwnd, SW_SHOW);
        SetForegroundWindow(state.quit_card_hwnd);
    }
}

fn hide_quit_overlay(state: &mut AppState) {
    state.quit_visible = false;
    state.quit_hover = QuitHit::Card;
    unsafe {
        ShowWindow(state.quit_card_hwnd, SW_HIDE);
        ShowWindow(state.quit_dim_hwnd, SW_HIDE);
    }
}

unsafe extern "system" fn quit_dim_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN | WM_RBUTTONUP => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        hide_quit_overlay(st);
                    }
                }
            });
            0
        }
        WM_KEYDOWN if wparam == 27 => {
            // Escape cancels
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        hide_quit_overlay(st);
                    }
                }
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn quit_card_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let qpad = 28.0_f32;
    let lw = QUIT_CARD_W + qpad * 2.0;
    let lh = QUIT_CARD_H + qpad * 2.0;
    match msg {
        // Block Alt+F4 / WM_CLOSE on the quit card; just hide it back to background.
        WM_CLOSE => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        hide_quit_overlay(st);
                    }
                }
            });
            0
        }
        WM_KEYDOWN if wparam == 27 => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        hide_quit_overlay(st);
                    }
                }
            });
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as f32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        let hit = quit_hit_test(x / st.scale, y / st.scale, lw, lh);
                        if hit != st.quit_hover {
                            st.quit_hover = hit;
                            push_quit_frame(st);
                        }
                        let cur = match hit {
                            QuitHit::Cancel | QuitHit::ConfirmQuit => IDC_HAND,
                            _ => IDC_ARROW,
                        };
                        SetCursor(LoadCursorW(std::ptr::null_mut(), cur));
                    }
                }
            });
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as f32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        match quit_hit_test(x / st.scale, y / st.scale, lw, lh) {
                            QuitHit::Cancel | QuitHit::Outside => hide_quit_overlay(st),
                            QuitHit::ConfirmQuit => {
                                hide_quit_overlay(st);
                                st.tracker.save_now();
                                let now_ep = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_secs())
                                    .unwrap_or(0);
                                st.config.timer_remaining_secs = Some(st.work_remaining.as_secs());
                                st.config.timer_saved_epoch = Some(now_ep);
                                st.config.save();
                                DestroyWindow(st.quit_card_hwnd);
                                DestroyWindow(st.quit_dim_hwnd);
                                DestroyWindow(st.hwnd);
                            }
                            QuitHit::Card => {}
                        }
                    }
                }
            });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // Never activate or steal focus/controls from Minecraft or any foreground app!
        WM_MOUSEACTIVATE => MA_NOACTIVATE,
        // Ignore Alt+F4 / WM_CLOSE on the break overlay: only Tray -> Quit can exit the app.
        WM_CLOSE => 0,
        WM_ENDSESSION => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        st.tracker.save_now();
                    }
                }
            });
            0
        }
        WM_TIMER if wparam == TIMER_TICK_ID => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        let actions: Vec<DashboardAction> = if let Ok(mut g) = st.shared.lock() {
                            g.pending_actions.drain(..).collect()
                        } else {
                            Vec::new()
                        };
                        for a in actions {
                            apply_action(st, a);
                        }

                        let now = Instant::now();
                        let dt = now.duration_since(st.last_tick).min(Duration::from_millis(250));
                        st.last_tick = now;
                        st.last_sec_accum += dt;

                        let mut needs_redraw = false;

                        if (st.opacity - st.target_opacity).abs() > 0.01 {
                            let speed = 5.5_f32 * dt.as_secs_f32();
                            if st.opacity < st.target_opacity {
                                st.opacity = (st.opacity + speed).min(st.target_opacity);
                            } else {
                                st.opacity = (st.opacity - speed).max(st.target_opacity);
                            }
                            needs_redraw = true;
                        } else if st.target_opacity == 0.0 && st.visible {
                            st.opacity = 0.0;
                            st.visible = false;
                            ShowWindow(st.hwnd, SW_HIDE);
                        }

                        if st.last_sec_accum >= Duration::from_secs(1) {
                            st.last_sec_accum -= Duration::from_secs(1);
                            let idle_ms = st.tracker.tick_1s(&st.config);
                            let threshold_ms = st.config.idle_minutes.max(1) * 60_000;
                            st.idle = idle_ms >= threshold_ms;

                            if st.mode == AppMode::Working
                                && !st.paused
                                && !(st.config.idle_pause && st.idle)
                            {
                                st.work_remaining =
                                    st.work_remaining.saturating_sub(Duration::from_secs(1));
                                if st.work_remaining.is_zero() {
                                    show_overlay(st);
                                }
                            }
                            let rem_s = st.work_remaining.as_secs();
                            if rem_s % 15 == 0 {
                                let now_ep = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map(|d| d.as_secs())
                                    .unwrap_or(0);
                                st.config.timer_remaining_secs = Some(rem_s);
                                st.config.timer_saved_epoch = Some(now_ep);
                                st.config.save();
                            }
                            update_tray_tooltip(st);
                            sync_shared(st);
                        }

                        if st.mode == AppMode::Resting {
                            let rest_dur = st.rest_duration();
                            let elapsed =
                                st.rest_started_at.map(|i| i.elapsed()).unwrap_or_default();
                            if elapsed >= rest_dur {
                                st.tracker.record_break_completed();
                                if st.config.sound_enabled {
                                    play_soft_chime();
                                }
                                let work_dur = st.work_duration();
                                finish_to_working(st, work_dur);
                            } else {
                                needs_redraw = true;
                            }
                        }

                        if needs_redraw && st.visible {
                            push_frame(st);
                        }
                    }
                }
            });
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as f32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        if !st.tracking_leave {
                            let mut tme = TRACKMOUSEEVENT {
                                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                                dwFlags: TME_LEAVE,
                                hwndTrack: hwnd,
                                dwHoverTime: 0,
                            };
                            TrackMouseEvent(&mut tme);
                            st.tracking_leave = true;
                        }
                        let ui = match st.mode {
                            AppMode::Resting => UiState::Resting {
                                remaining_ms: 14_000,
                                total_ms: 20_000,
                            },
                            _ => UiState::WaitingForClick,
                        };
                        let zone = hit_test(x / st.scale, y / st.scale, ui);
                        if zone != st.hover {
                            st.hover = zone;
                            if st.visible {
                                push_frame(st);
                            }
                        }
                        let cur = if zone != HitZone::None { IDC_HAND } else { IDC_ARROW };
                        SetCursor(LoadCursorW(std::ptr::null_mut(), cur));
                    }
                }
            });
            0
        }
        WM_MOUSELEAVE => {
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        st.tracking_leave = false;
                        if st.hover != HitZone::None {
                            st.hover = HitZone::None;
                            if st.visible {
                                push_frame(st);
                            }
                        }
                    }
                }
            });
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as f32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        let ui = match st.mode {
                            AppMode::Resting => UiState::Resting {
                                remaining_ms: 14_000,
                                total_ms: 20_000,
                            },
                            _ => UiState::WaitingForClick,
                        };
                        match hit_test(x / st.scale, y / st.scale, ui) {
                            HitZone::Start | HitZone::Hero => start_resting(st),
                            HitZone::Snooze => {
                                st.tracker.record_break_snoozed();
                                finish_to_working(st, SNOOZE_DURATION);
                            }
                            HitZone::Skip => {
                                st.tracker.record_break_skipped();
                                let dur = st.work_duration();
                                finish_to_working(state_ref_fix(st), dur);
                            }
                            HitZone::None => {}
                        }
                    }
                }
            });
            0
        }
        WM_TRAY => {
            let event = (lparam & 0xFFFF) as u32;
            if event == WM_RBUTTONUP {
                APP.with(|cell| {
                    let ptr: *const AppState = cell.borrow().as_ref().unwrap();
                    show_tray_menu(&*ptr);
                });
            } else if event == WM_LBUTTONUP {
                APP.with(|cell| {
                    if let Ok(mut opt) = cell.try_borrow_mut() {
                        if let Some(st) = opt.as_mut() {
                            st.tracker.record_dashboard_open();
                            sync_shared(st);
                            open_dashboard_window(st.port);
                        }
                    }
                });
            }
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_TICK_ID);
            APP.with(|cell| {
                if let Ok(mut opt) = cell.try_borrow_mut() {
                    if let Some(st) = opt.as_mut() {
                        st.tracker.save_now();
                        if st.tray_added {
                            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                            nid.hWnd = hwnd;
                            nid.uID = 1;
                            Shell_NotifyIconW(NIM_DELETE, &nid);
                            st.tray_added = false;
                        }
                        if !st.tray_icon.is_null() {
                            DestroyIcon(st.tray_icon);
                        }
                    }
                }
            });
            PostQuitMessage(0);
            0
        }
        _ => {
            let show_msg = SHOW_DASH_MSG.load(std::sync::atomic::Ordering::Relaxed);
            if show_msg != 0 && msg == show_msg {
                APP.with(|cell| {
                    if let Ok(mut opt) = cell.try_borrow_mut() {
                        if let Some(st) = opt.as_mut() {
                            st.tracker.record_dashboard_open();
                            sync_shared(st);
                            open_dashboard_window(st.port);
                        }
                    }
                });
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

#[inline]
fn state_ref_fix(st: &mut AppState) -> &mut AppState {
    st
}

fn main() {
    let args: Vec<String> = env::args().collect();

    if args.iter().any(|a| a == "--preview") {
        let fonts = Fonts::load_system();
        let pm_a = render_card(&fonts, UiState::WaitingForClick, HitZone::None, 20, 2.0);
        save_pixmap_png(&pm_a, "../look-away-drafts/rust_overlay_state_a.png");
        let pm_b = render_card(
            &fonts,
            UiState::Resting {
                remaining_ms: 14_000,
                total_ms: 20_000,
            },
            HitZone::None,
            20,
            2.0,
        );
        save_pixmap_png(&pm_b, "../look-away-drafts/rust_overlay_state_b.png");
        let pm_quit = render_quit_card(&fonts, QuitHit::Card, 2.0);
        save_pixmap_png(&pm_quit, "../look-away-drafts/quit_preview.png");
        return;
    }

    let show_now = args.iter().any(|a| a == "--show-now");
    let silent_boot = args.iter().any(|a| a == "--silent");

    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let show_msg_name = to_wide("LookAway202020_ShowDashboard");
        let show_msg = RegisterWindowMessageW(show_msg_name.as_ptr());
        SHOW_DASH_MSG.store(show_msg, std::sync::atomic::Ordering::Relaxed);

        let mutex_name = to_wide("Global\\LookAway202020_SingleInstance");
        let _mutex = CreateMutexW(std::ptr::null(), 1, mutex_name.as_ptr());
        if windows_sys::Win32::Foundation::GetLastError() == 183 {
            // Already running: if user clicked the app manually, open its dashboard.
            if !silent_boot && show_msg != 0 {
                PostMessageW(HWND_BROADCAST, show_msg, 0, 0);
            }
            return;
        }

        let (cfg, first_run) = Config::load();
        ensure_start_menu_shortcut();
        if first_run {
            let _ = set_autostart(cfg.auto_start);
            cfg.save();
        }

        let mut init_work = Duration::from_secs((cfg.work_minutes.max(1) as u64) * 60);
        // Resume remaining break timer if restarted recently (within work interval).
        let now_epoch = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if let (Some(rem), Some(saved_at)) = (cfg.timer_remaining_secs, cfg.timer_saved_epoch) {
            let gap = now_epoch.saturating_sub(saved_at);
            if gap < 600 && rem > 0 && rem <= init_work.as_secs() {
                init_work = Duration::from_secs(rem);
            }
        }
        let tracker = Tracker::new();
        let shared = Arc::new(Mutex::new(SharedState {
            status: StatusSnapshot {
                today: today_date(),
                mode: "working".to_string(),
                paused: false,
                idle: false,
                timer_seconds_left: init_work.as_secs() as u32,
                playing_bg_now: Vec::new(),
                config: ConfigJson::from(&cfg),
            },
            today_log: tracker.today.clone(),
            pending_actions: Vec::new(),
        }));

        let port = start_server(Arc::clone(&shared));

        let dpi = GetDpiForSystem();
        let scale = (dpi as f32 / 96.0).clamp(1.0, 2.5);
        let hinst: HINSTANCE = GetModuleHandleW(std::ptr::null());
        let cls_name = to_wide("LookAwayCloudPorcelainOverlay");

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let w = (WIN_W * scale).round() as i32;
        let h = (WIN_H * scale).round() as i32;
        let ex_style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let hwnd = CreateWindowExW(
            ex_style,
            cls_name.as_ptr(),
            to_wide("Look Away").as_ptr(),
            WS_POPUP,
            4,
            4,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return;
        }

        let tray_icon = create_tray_hicon();
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = 1;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        nid.hIcon = tray_icon;
        let tip = to_wide("Look Away · 20-20-20 & Wellbeing");
        let len = tip.len().min(nid.szTip.len() - 1);
        nid.szTip[..len].copy_from_slice(&tip[..len]);
        let tray_added = Shell_NotifyIconW(NIM_ADD, &nid) != 0;

        // Fullscreen dimmed backdrop + centered Cloud Porcelain quit confirmation card
        let dim_cls = to_wide("LookAwayQuitDim");
        let wc_dim = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(quit_dim_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: windows_sys::Win32::Graphics::Gdi::CreateSolidBrush(0x001E1610),
            lpszMenuName: std::ptr::null(),
            lpszClassName: dim_cls.as_ptr(),
        };
        RegisterClassW(&wc_dim);
        let sw = GetSystemMetrics(SM_CXSCREEN);
        let sh = GetSystemMetrics(SM_CYSCREEN);
        let quit_dim_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            dim_cls.as_ptr(),
            to_wide("Quit Look Away").as_ptr(),
            WS_POPUP,
            0,
            0,
            sw,
            sh,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        SetLayeredWindowAttributes(quit_dim_hwnd, 0, 128, LWA_ALPHA);

        let qcard_cls = to_wide("LookAwayQuitCard");
        let wc_qc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(quit_card_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: qcard_cls.as_ptr(),
        };
        RegisterClassW(&wc_qc);
        let qpad = 28.0_f32;
        let qw = ((QUIT_CARD_W + qpad * 2.0) * scale).round() as i32;
        let qh = ((QUIT_CARD_H + qpad * 2.0) * scale).round() as i32;
        let quit_card_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            qcard_cls.as_ptr(),
            to_wide("Quit Look Away").as_ptr(),
            WS_POPUP,
            (sw - qw) / 2,
            (sh - qh) / 2,
            qw,
            qh,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );

        let fonts = Fonts::load_system();
    let mut app_state = AppState {
            hwnd,
            fonts,
            scale,
            mode: if show_now {
                AppMode::WaitingForClick
            } else {
                AppMode::Working
            },
            paused: false,
            idle: false,
            work_remaining: init_work,
            rest_started_at: None,
            last_tick: Instant::now(),
            last_sec_accum: Duration::ZERO,
            opacity: 0.0,
            target_opacity: if show_now { 1.0 } else { 0.0 },
            hover: HitZone::None,
            tracking_leave: false,
            visible: false,
            config: cfg,
            tracker,
            shared,
            port,
            tray_icon,
            tray_added,
            quit_dim_hwnd,
            quit_card_hwnd,
            quit_hover: QuitHit::Card,
            quit_visible: false,
        };

        if show_now {
            show_overlay(&mut app_state);
        } else if !silent_boot {
            open_dashboard_window(port);
        }
        sync_shared(&app_state);
        APP.with(|cell| *cell.borrow_mut() = Some(app_state));

        SetTimer(hwnd, TIMER_TICK_ID, 33, None);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
