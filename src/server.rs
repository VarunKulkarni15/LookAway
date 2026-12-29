use crate::config::Config;
use crate::icons::get_exe_icon_png;
use crate::tracker::{compute_app_week_stats, days_ago_date, load_day_log, today_date, DayLog};
use serde::Serialize;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

const DASHBOARD_HTML: &str = include_str!("dashboard.html");
const APP_ICO: &[u8] = include_bytes!("../assets/app.ico");

#[derive(Clone, Debug, Default, Serialize)]
pub struct StatusSnapshot {
    pub today: String,
    pub mode: String, // "working" | "waiting" | "resting"
    pub paused: bool,
    pub idle: bool,
    pub timer_seconds_left: u32,
    pub playing_bg_now: Vec<String>,
    pub config: ConfigJson,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ConfigJson {
    pub sound_enabled: bool,
    pub idle_pause: bool,
    pub auto_start: bool,
    pub work_minutes: u32,
    pub rest_seconds: u32,
    pub idle_minutes: u32,
    pub ignored_apps: String,
}

impl From<&Config> for ConfigJson {
    fn from(c: &Config) -> Self {
        Self {
            sound_enabled: c.sound_enabled,
            idle_pause: c.idle_pause,
            auto_start: c.auto_start,
            work_minutes: c.work_minutes,
            rest_seconds: c.rest_seconds,
            idle_minutes: c.idle_minutes,
            ignored_apps: c.ignored_apps.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum DashboardAction {
    TriggerBreak,
    ResetTimer,
    Snooze,
    TogglePause,
    ToggleSound,
    ToggleIdle,
    ToggleAutostart,
    UpdateSettings {
        work_minutes: u32,
        rest_seconds: u32,
        idle_minutes: u32,
        ignored_apps: String,
    },
}

pub struct SharedState {
    pub status: StatusSnapshot,
    pub today_log: DayLog,
    pub pending_actions: Vec<DashboardAction>,
}

pub fn start_server(shared: Arc<Mutex<SharedState>>) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback server");
    let port = listener.local_addr().expect("local addr").port();

    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let shared = Arc::clone(&shared);
            thread::spawn(move || {
                let _ = handle_client(stream, shared);
            });
        }
    });

    port
}

fn handle_client(mut stream: TcpStream, shared: Arc<Mutex<SharedState>>) -> std::io::Result<()> {
    stream.set_read_timeout(Some(std::time::Duration::from_secs(2)))?;
    let mut buf = [0u8; 16384];
    let n = stream.read(&mut buf)?;
    if n == 0 {
        return Ok(());
    }
    let req = String::from_utf8_lossy(&buf[..n]);
    let mut lines = req.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("GET");
    let target = parts.next().unwrap_or("/");

    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };

    if method == "POST" && path == "/api/action" {
        let body = req.split("\r\n\r\n").nth(1).unwrap_or("");
        let parsed: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
        let action = parsed.get("action").and_then(|v| v.as_str()).unwrap_or("");
        let act = match action {
            "trigger_break" => Some(DashboardAction::TriggerBreak),
            "reset_timer" => Some(DashboardAction::ResetTimer),
            "snooze" => Some(DashboardAction::Snooze),
            "toggle_pause" => Some(DashboardAction::TogglePause),
            "toggle_sound" => Some(DashboardAction::ToggleSound),
            "toggle_idle" => Some(DashboardAction::ToggleIdle),
            "toggle_autostart" => Some(DashboardAction::ToggleAutostart),
            "update_settings" => Some(DashboardAction::UpdateSettings {
                work_minutes: parsed.get("work_minutes").and_then(|v| v.as_u64()).unwrap_or(20) as u32,
                rest_seconds: parsed.get("rest_seconds").and_then(|v| v.as_u64()).unwrap_or(20) as u32,
                idle_minutes: parsed.get("idle_minutes").and_then(|v| v.as_u64()).unwrap_or(2) as u32,
                ignored_apps: parsed
                    .get("ignored_apps")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string(),
            }),
            _ => None,
        };
        if let Some(a) = act {
            if let Ok(mut g) = shared.lock() {
                g.pending_actions.push(a);
            }
        }
        return write_resp(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#);
    }

    match path {
        "/" | "/index.html" => {
            write_resp(&mut stream, "200 OK", "text/html; charset=utf-8", DASHBOARD_HTML.as_bytes())
        }
        "/favicon.ico" => {
            write_resp_cached(&mut stream, "200 OK", "image/x-icon", APP_ICO)
        }
        "/api/status" => {
            let json = shared
                .lock()
                .ok()
                .and_then(|g| serde_json::to_vec(&g.status).ok())
                .unwrap_or_else(|| b"{}".to_vec());
            write_resp(&mut stream, "200 OK", "application/json", &json)
        }
        "/api/day" => {
            let date = query_param(query, "date").unwrap_or_else(today_date);
            let today = today_date();
            let log = if date == today {
                shared
                    .lock()
                    .ok()
                    .map(|g| g.today_log.clone())
                    .unwrap_or_else(|| load_day_log(&today))
            } else {
                load_day_log(&date)
            };
            let json = serde_json::to_vec(&log).unwrap_or_else(|_| b"{}".to_vec());
            write_resp(&mut stream, "200 OK", "application/json", &json)
        }
        "/api/week" => {
            let today = today_date();
            let today_log = shared
                .lock()
                .ok()
                .map(|g| g.today_log.clone())
                .unwrap_or_else(|| load_day_log(&today));
            #[derive(Serialize)]
            struct WeekDay {
                date: String,
                total_seconds: u64,
                bg_audio_seconds: u64,
                breaks_completed: u32,
            }
            #[derive(Serialize)]
            struct WeekResp {
                days: Vec<WeekDay>,
                prev_week_total_seconds: u64,
                total_breaks: u32,
            }
            let mut days = Vec::with_capacity(7);
            let mut total_breaks = 0u32;
            for back in (0..7).rev() {
                let d = days_ago_date(back);
                let l = if d == today {
                    today_log.clone()
                } else {
                    load_day_log(&d)
                };
                total_breaks += l.breaks_completed;
                days.push(WeekDay {
                    date: d,
                    total_seconds: l.total_seconds,
                    bg_audio_seconds: l.total_bg_audio_seconds,
                    breaks_completed: l.breaks_completed,
                });
            }
            let mut prev_week_total_seconds = 0u64;
            for back in 7..14 {
                let d = days_ago_date(back);
                prev_week_total_seconds += load_day_log(&d).total_seconds;
            }
            let json = serde_json::to_vec(&WeekResp {
                days,
                prev_week_total_seconds,
                total_breaks,
            })
            .unwrap_or_else(|_| b"{}".to_vec());
            write_resp(&mut stream, "200 OK", "application/json", &json)
        }
        "/api/app" => {
            let name = query_param(query, "name").unwrap_or_default();
            let today_log = shared
                .lock()
                .ok()
                .map(|g| g.today_log.clone())
                .unwrap_or_else(|| load_day_log(&today_date()));
            let stats = compute_app_week_stats(&name, &today_log);
            let json = serde_json::to_vec(&stats).unwrap_or_else(|_| b"{}".to_vec());
            write_resp(&mut stream, "200 OK", "application/json", &json)
        }
        "/api/icon" => {
            let exe_path = query_param(query, "path").unwrap_or_default();
            if let Some(png_bytes) = get_exe_icon_png(&exe_path) {
                write_resp_cached(&mut stream, "200 OK", "image/png", &png_bytes)
            } else {
                write_resp(&mut stream, "404 Not Found", "text/plain", b"no icon")
            }
        }
        _ => write_resp(&mut stream, "404 Not Found", "text/plain", b"not found"),
    }
}

fn write_resp_cached(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: public, max-age=86400, immutable\r\nConnection: close\r\n\r\n",
        status,
        content_type,
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn write_resp(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let header = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status,
        content_type,
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn query_param(query: &str, key: &str) -> Option<String> {
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(percent_decode(v));
            }
        }
    }
    None
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                    out.push((h << 4) | l);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
