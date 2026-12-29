use crate::audio::get_active_audio_exes;
use crate::config::Config;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, SYSTEMTIME};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
};

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct AppEntry {
    pub exe_path: String,
    pub name: String,
    pub seconds: u64,
    #[serde(default)]
    pub bg_audio_seconds: u64,
    pub opens: u32,
    #[serde(default)]
    pub breaks: u32,
    pub first_seen: String,
    pub last_seen: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DayLog {
    pub date: String,
    pub total_seconds: u64,
    #[serde(default)]
    pub total_bg_audio_seconds: u64,
    pub desktop_opens: u32,
    pub first_mouse_time: Option<String>,
    #[serde(default)]
    pub first_mouse_minute: Option<u32>,
    pub first_app_name: Option<String>,
    pub first_app_exe: Option<String>,
    pub first_app_time: Option<String>,
    pub breaks_completed: u32,
    pub breaks_snoozed: u32,
    pub breaks_skipped: u32,
    pub hourly_seconds: [u64; 24],
    pub apps: HashMap<String, AppEntry>,
}

impl DayLog {
    pub fn new(date: String) -> Self {
        Self {
            date,
            total_seconds: 0,
            total_bg_audio_seconds: 0,
            desktop_opens: 0,
            first_mouse_time: None,
            first_mouse_minute: None,
            first_app_name: None,
            first_app_exe: None,
            first_app_time: None,
            breaks_completed: 0,
            breaks_snoozed: 0,
            breaks_skipped: 0,
            hourly_seconds: [0; 24],
            apps: HashMap::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct AppWeekDay {
    pub date: String,
    pub seconds: u64,
    pub bg_audio_seconds: u64,
    pub opens: u32,
    pub breaks: u32,
}

#[derive(Clone, Debug, Serialize)]
pub struct AppWeekStats {
    pub name: String,
    pub exe_path: String,
    pub total_seconds: u64,
    pub total_bg_audio_seconds: u64,
    pub total_opens: u32,
    pub total_breaks: u32,
    pub avg_session_seconds: u64,
    pub first_seen_today: String,
    pub last_seen_today: String,
    pub days: Vec<AppWeekDay>,
}

pub fn local_now() -> SYSTEMTIME {
    unsafe {
        let mut st: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut st);
        st
    }
}

pub fn format_date(st: &SYSTEMTIME) -> String {
    format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)
}

pub fn format_time_12h(st: &SYSTEMTIME) -> String {
    let h = st.wHour;
    let suffix = if h >= 12 { "PM" } else { "AM" };
    let h12 = match h % 12 {
        0 => 12,
        n => n,
    };
    format!("{:02}:{:02} {}", h12, st.wMinute, suffix)
}

pub fn today_date() -> String {
    format_date(&local_now())
}

pub fn days_ago_date(days_back: i32) -> String {
    let st = local_now();
    let (y, m, d) = add_days(st.wYear as i32, st.wMonth as i32, st.wDay as i32, -days_back);
    format!("{:04}-{:02}-{:02}", y, m, d)
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

fn days_in_month(y: i32, m: i32) -> i32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(y) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

pub fn add_days(mut y: i32, mut m: i32, mut d: i32, delta: i32) -> (i32, i32, i32) {
    d += delta;
    while d < 1 {
        m -= 1;
        if m < 1 {
            m = 12;
            y -= 1;
        }
        d += days_in_month(y, m);
    }
    while d > days_in_month(y, m) {
        d -= days_in_month(y, m);
        m += 1;
        if m > 12 {
            m = 1;
            y += 1;
        }
    }
    (y, m, d)
}

pub fn logs_dir() -> Option<PathBuf> {
    let appdata = env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("LookAway202020").join("logs"))
}

pub fn load_day_log(date: &str) -> DayLog {
    if let Some(dir) = logs_dir() {
        let p = dir.join(format!("{}.json", date));
        if let Ok(text) = fs::read_to_string(&p) {
            if let Ok(log) = serde_json::from_str::<DayLog>(&text) {
                return log;
            }
        }
    }
    DayLog::new(date.to_string())
}

pub fn save_day_log(log: &DayLog) {
    if let Some(dir) = logs_dir() {
        let _ = fs::create_dir_all(&dir);
        let p = dir.join(format!("{}.json", log.date));
        if let Ok(json) = serde_json::to_string_pretty(log) {
            let tmp = dir.join(format!("{}.json.tmp", log.date));
            if fs::write(&tmp, json).is_ok() {
                let _ = fs::rename(&tmp, &p);
            }
        }
    }
}

pub fn compute_app_week_stats(app_name: &str, today_log: &DayLog) -> AppWeekStats {
    let today = today_date();
    let mut days = Vec::with_capacity(7);
    let mut total_seconds = 0u64;
    let mut total_bg_audio_seconds = 0u64;
    let mut total_opens = 0u32;
    let mut total_breaks = 0u32;
    let mut exe_path = String::new();
    let mut first_seen_today = String::new();
    let mut last_seen_today = String::new();

    for back in (0..7).rev() {
        let d = days_ago_date(back);
        let log = if d == today {
            today_log.clone()
        } else {
            load_day_log(&d)
        };
        if let Some(e) = log.apps.get(app_name) {
            if !e.exe_path.is_empty() {
                exe_path = e.exe_path.clone();
            }
            if d == today {
                first_seen_today = e.first_seen.clone();
                last_seen_today = e.last_seen.clone();
            }
            total_seconds += e.seconds;
            total_bg_audio_seconds += e.bg_audio_seconds;
            total_opens += e.opens;
            total_breaks += e.breaks;
            days.push(AppWeekDay {
                date: d,
                seconds: e.seconds,
                bg_audio_seconds: e.bg_audio_seconds,
                opens: e.opens,
                breaks: e.breaks,
            });
        } else {
            days.push(AppWeekDay {
                date: d,
                seconds: 0,
                bg_audio_seconds: 0,
                opens: 0,
                breaks: 0,
            });
        }
    }

    let avg_session_seconds = if total_opens > 0 {
        total_seconds / total_opens as u64
    } else {
        0
    };

    AppWeekStats {
        name: app_name.to_string(),
        exe_path,
        total_seconds,
        total_bg_audio_seconds,
        total_opens,
        total_breaks,
        avg_session_seconds,
        first_seen_today,
        last_seen_today,
        days,
    }
}

pub fn get_idle_millis() -> u32 {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii) == 0 {
            return 0;
        }
        let now = windows_sys::Win32::System::SystemInformation::GetTickCount();
        now.wrapping_sub(lii.dwTime)
    }
}

/// Returns (exe_path, friendly_name) for the currently focused foreground window.
pub fn get_foreground_app() -> Option<(String, String)> {
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0 {
            return None;
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return None;
        }
        let exe_path = String::from_utf16_lossy(&buf[..len as usize]);

        let mut title_buf = vec![0u16; 256];
        let title_len = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
        let win_title = if title_len > 0 {
            String::from_utf16_lossy(&title_buf[..title_len as usize])
        } else {
            String::new()
        };

        let friendly = friendly_app_name(&exe_path, &win_title);
        Some((exe_path, friendly))
    }
}

pub fn friendly_app_name(exe_path: &str, win_title: &str) -> String {
    let lower_path = exe_path.to_lowercase();
    let stem = Path::new(exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("App");
    let lower = stem.to_lowercase();

    if lower.contains("minecraft") || lower_path.contains("minecraft") {
        if win_title.to_lowercase().contains("flarial") || lower_path.contains("flarial") {
            return "Minecraft (Flarial)".to_string();
        }
        return "Minecraft Bedrock".to_string();
    }
    if lower.contains("flarial") {
        return "Flarial Client".to_string();
    }
    match lower.as_str() {
        "chrome" => "Google Chrome".to_string(),
        "msedge" => "Microsoft Edge".to_string(),
        "firefox" => "Firefox".to_string(),
        "brave" => "Brave Browser".to_string(),
        "opera" => "Opera".to_string(),
        "discord" => "Discord".to_string(),
        "spotify" => "Spotify".to_string(),
        "vlc" => "VLC Player".to_string(),
        "applemusic" => "Apple Music".to_string(),
        "code" => "VS Code".to_string(),
        "explorer" => "File Explorer".to_string(),
        "windowsterminal" => "Terminal".to_string(),
        "powershell" | "pwsh" => "PowerShell".to_string(),
        "cmd" => "Command Prompt".to_string(),
        "notepad" => "Notepad".to_string(),
        "steam" | "steamwebhelper" => "Steam".to_string(),
        "obs64" | "obs32" => "OBS Studio".to_string(),
        "applicationframehost" => {
            let trimmed = win_title.trim();
            if !trimmed.is_empty() {
                if trimmed.to_lowercase().contains("minecraft") {
                    return "Minecraft Bedrock".to_string();
                }
                return trimmed.chars().take(28).collect();
            }
            "Windows App".to_string()
        }
        "look-away" => "Look Away".to_string(),
        _ => {
            let cleaned = stem.replace('_', " ").replace('-', " ");
            cleaned
                .split_whitespace()
                .map(|w| {
                    let mut c = w.chars();
                    match c.next() {
                        None => String::new(),
                        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        }
    }
}

pub struct Tracker {
    pub today: DayLog,
    pub playing_bg_now: Vec<String>,
    last_app_key: Option<String>,
    last_save_tick: u32,
    audio_hangover: HashMap<String, (String, u8)>, // lower_name -> (exe_path, secs_left)
    was_idle: bool,
    last_input_tick: u32,
    /// Trailing seconds buffered since last physical input so we can retroactively trim them on AFK.
    pending_idle_log: Vec<(String, usize)>, // (app_name, hour)
}

impl Tracker {
    pub fn new() -> Self {
        let now = local_now();
        let date = format_date(&now);
        let mut today = load_day_log(&date);
        today.desktop_opens += 1;
        save_day_log(&today);

        Self {
            today,
            playing_bg_now: Vec::new(),
            last_app_key: None,
            last_save_tick: 0,
            audio_hangover: HashMap::new(),
            was_idle: false,
            last_input_tick: get_last_input_tick(),
            pending_idle_log: Vec::new(),
        }
    }

    pub fn record_dashboard_open(&mut self) {
        self.roll_day_if_needed();
        self.today.desktop_opens += 1;
        save_day_log(&self.today);
    }

    pub fn record_break_completed(&mut self) {
        self.roll_day_if_needed();
        self.today.breaks_completed += 1;
        if let Some(ref key) = self.last_app_key {
            if let Some(entry) = self.today.apps.get_mut(key) {
                entry.breaks += 1;
            }
        }
        save_day_log(&self.today);
    }

    pub fn record_break_snoozed(&mut self) {
        self.roll_day_if_needed();
        self.today.breaks_snoozed += 1;
        save_day_log(&self.today);
    }

    pub fn record_break_skipped(&mut self) {
        self.roll_day_if_needed();
        self.today.breaks_skipped += 1;
        save_day_log(&self.today);
    }

    fn roll_day_if_needed(&mut self) {
        let d = today_date();
        if self.today.date != d {
            save_day_log(&self.today);
            self.today = load_day_log(&d);
            self.last_app_key = None;
        }
    }

    /// Call once per second. Returns current idle millis.
    pub fn tick_1s(&mut self, cfg: &Config) -> u32 {
        self.roll_day_if_needed();
        let now = local_now();
        let now_str = format_time_12h(&now);
        let idle_ms = get_idle_millis();
        let cur_input_tick = get_last_input_tick();

        // Record earliest real mouse/keyboard activity of the day.
        if self.today.first_mouse_time.is_none()
            && (cur_input_tick != self.last_input_tick || idle_ms < 5_000)
        {
            self.today.first_mouse_time = Some(now_str.clone());
            self.today.first_mouse_minute = Some(now.wHour as u32 * 60 + now.wMinute as u32);
        }
        // If real input happened or foreground media is playing, confirm pending seconds.
        let input_moved = cur_input_tick != self.last_input_tick;
        if input_moved || idle_ms < 2_000 {
            self.pending_idle_log.clear();
        }
        self.last_input_tick = cur_input_tick;

        // Poll active audio every second with a 6s hangover so quiet scenes/gaps don't drop time.
        let active_exes = get_active_audio_exes();
        for exe in active_exes {
            let key = friendly_app_name(&exe, "").to_lowercase();
            self.audio_hangover.insert(key, (exe, 6));
        }
        let mut still_active = Vec::new();
        self.audio_hangover.retain(|_, (exe, ttl)| {
            if *ttl == 0 {
                return false;
            }
            *ttl -= 1;
            still_active.push(exe.clone());
            true
        });

        let fg_app = get_foreground_app();
        let fg_playing_audio = fg_app
            .as_ref()
            .map(|(_, n)| self.audio_hangover.contains_key(&n.to_lowercase()))
            .unwrap_or(false);
        if fg_playing_audio {
            self.pending_idle_log.clear();
        }

        let idle_threshold_ms = cfg.idle_minutes.max(1) * 60_000;
        let is_idle = idle_ms >= idle_threshold_ms;
        // ManicTime / ActivityWatch heuristic: active foreground audio keeps user non-AFK.
        let effective_idle = is_idle && !fg_playing_audio;

        let was_prev_idle = self.was_idle;
        if effective_idle != self.was_idle {
            if effective_idle && !was_prev_idle && !self.pending_idle_log.is_empty() {
                // Retroactively trim the trailing idle seconds counted before threshold tripped.
                let trim_list = std::mem::take(&mut self.pending_idle_log);
                for (app_name, hour) in trim_list {
                    self.today.total_seconds = self.today.total_seconds.saturating_sub(1);
                    if hour < 24 {
                        self.today.hourly_seconds[hour] =
                            self.today.hourly_seconds[hour].saturating_sub(1);
                    }
                    if let Some(entry) = self.today.apps.get_mut(&app_name) {
                        entry.seconds = entry.seconds.saturating_sub(1);
                    }
                }
            } else if was_prev_idle && !effective_idle {
                self.today.desktop_opens += 1;
            }
            self.was_idle = effective_idle;
        }

        let mut fg_name_lower = String::new();
        let mut fg_name_opt = None;

        if !effective_idle {
            self.today.total_seconds += 1;
            let hour = (now.wHour as usize).min(23);
            self.today.hourly_seconds[hour] += 1;

            if let Some((exe_path, name)) = fg_app {
                if !cfg.is_ignored(&name, &exe_path) {
                    fg_name_lower = name.to_lowercase();
                    fg_name_opt = Some(name.clone());

                    if self.today.first_app_name.is_none() {
                        self.today.first_app_name = Some(name.clone());
                        self.today.first_app_exe = Some(exe_path.clone());
                        self.today.first_app_time = Some(now_str.clone());
                    }

                    let switched = self.last_app_key.as_deref() != Some(name.as_str());
                    let entry = self.today.apps.entry(name.clone()).or_insert_with(|| AppEntry {
                        exe_path: exe_path.clone(),
                        name: name.clone(),
                        seconds: 0,
                        bg_audio_seconds: 0,
                        opens: 0,
                        breaks: 0,
                        first_seen: now_str.clone(),
                        last_seen: now_str.clone(),
                    });
                    entry.seconds += 1;
                    entry.last_seen = now_str.clone();
                    if entry.exe_path.is_empty() {
                        entry.exe_path = exe_path;
                    }
                    if switched {
                        entry.opens += 1;
                        self.last_app_key = Some(name.clone());
                    }

                    if !fg_playing_audio && !input_moved && idle_ms >= 2_000 {
                        // Cap buffer safely at idle_minutes + 10s
                        let cap = (cfg.idle_minutes.max(1) as usize) * 60 + 10;
                        if self.pending_idle_log.len() < cap {
                            self.pending_idle_log.push((name, hour));
                        }
                    }
                }
            }
        }

        self.playing_bg_now.clear();
        for exe in &still_active {
            let name = friendly_app_name(exe, "");
            if cfg.is_ignored(&name, exe) {
                continue;
            }
            // Only count as background audio when it's NOT the currently focused foreground app.
            if !effective_idle && name.to_lowercase() == fg_name_lower && fg_name_opt.is_some() {
                continue;
            }
            if !self.playing_bg_now.contains(&name) {
                self.playing_bg_now.push(name.clone());
            }
            self.today.total_bg_audio_seconds += 1;
            let entry = self.today.apps.entry(name.clone()).or_insert_with(|| AppEntry {
                exe_path: exe.clone(),
                name,
                seconds: 0,
                bg_audio_seconds: 0,
                opens: 0,
                breaks: 0,
                first_seen: now_str.clone(),
                last_seen: now_str.clone(),
            });
            entry.bg_audio_seconds += 1;
            entry.last_seen = now_str.clone();
            if entry.exe_path.is_empty() {
                entry.exe_path = exe.clone();
            }
        }

        self.last_save_tick += 1;
        if self.last_save_tick >= 15 {
            self.last_save_tick = 0;
            save_day_log(&self.today);
        }

        if effective_idle {
            idle_ms
        } else {
            0
        }
    }

    pub fn save_now(&self) {
        save_day_log(&self.today);
    }
}

fn get_last_input_tick() -> u32 {
    unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii) == 0 {
            0
        } else {
            lii.dwTime
        }
    }
}
