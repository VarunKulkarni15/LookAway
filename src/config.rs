use std::env;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};

const CREATE_NO_WINDOW: u32 = 0x08000000;

const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APP_VALUE_NAME: &str = "LookAway202020";

#[derive(Clone, Debug)]
pub struct Config {
    pub sound_enabled: bool,
    pub auto_start: bool,
    pub idle_pause: bool,
    pub work_minutes: u32,
    pub rest_seconds: u32,
    pub idle_minutes: u32,
    pub ignored_apps: String,
    pub timer_remaining_secs: Option<u64>,
    pub timer_saved_epoch: Option<u64>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            sound_enabled: true,
            auto_start: true,
            idle_pause: true,
            work_minutes: 20,
            rest_seconds: 20,
            idle_minutes: 3,
            ignored_apps: "flarial.launcher,lockapp,searchhost,startmenuexperiencehost,shellexperiencehost".to_string(),
            timer_remaining_secs: None,
            timer_saved_epoch: None,
        }
    }
}

impl Config {
    pub fn is_ignored(&self, name: &str, exe_path: &str) -> bool {
        let nl = name.to_lowercase();
        let pl = exe_path.to_lowercase();
        for tok in self.ignored_apps.split(',') {
            let t = tok.trim().to_lowercase();
            if !t.is_empty() && (nl.contains(&t) || pl.contains(&t)) {
                return true;
            }
        }
        false
    }
}

fn config_path() -> Option<PathBuf> {
    let appdata = env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("LookAway202020").join("config.ini"))
}

impl Config {
    pub fn load() -> (Self, bool) {
        let mut cfg = Self::default();
        let mut first_run = true;

        if let Some(path) = config_path() {
            if let Ok(content) = fs::read_to_string(&path) {
                first_run = false;
                for line in content.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    if let Some((k, v)) = line.split_once('=') {
                        let k = k.trim();
                        let v = v.trim();
                        let flag = matches!(v, "1" | "true" | "yes" | "on");
                        match k {
                            "sound_enabled" => cfg.sound_enabled = flag,
                            "auto_start" => cfg.auto_start = flag,
                            "idle_pause" => cfg.idle_pause = flag,
                            "work_minutes" => {
                                if let Ok(n) = v.parse::<u32>() {
                                    cfg.work_minutes = n.clamp(1, 180);
                                }
                            }
                            "rest_seconds" => {
                                if let Ok(n) = v.parse::<u32>() {
                                    cfg.rest_seconds = n.clamp(5, 300);
                                }
                            }
                            "idle_minutes" => {
                                if let Ok(n) = v.parse::<u32>() {
                                    cfg.idle_minutes = n.clamp(1, 30);
                                }
                            }
                            "ignored_apps" => cfg.ignored_apps = v.to_string(),
                            "timer_remaining_secs" => {
                                cfg.timer_remaining_secs = v.parse::<u64>().ok();
                            }
                            "timer_saved_epoch" => {
                                cfg.timer_saved_epoch = v.parse::<u64>().ok();
                            }
                            _ => {}
                        }
                    }
                }
            }
        }

        if !first_run {
            cfg.auto_start = is_autostart_enabled();
        }
        (cfg, first_run)
    }

    pub fn save(&self) {
        if let Some(path) = config_path() {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let data = format!(
                "sound_enabled={}\nauto_start={}\nidle_pause={}\nwork_minutes={}\nrest_seconds={}\nidle_minutes={}\nignored_apps={}\ntimer_remaining_secs={}\ntimer_saved_epoch={}\n",
                if self.sound_enabled { 1 } else { 0 },
                if self.auto_start { 1 } else { 0 },
                if self.idle_pause { 1 } else { 0 },
                self.work_minutes,
                self.rest_seconds,
                self.idle_minutes,
                self.ignored_apps,
                self.timer_remaining_secs.map(|n| n.to_string()).unwrap_or_default(),
                self.timer_saved_epoch.map(|n| n.to_string()).unwrap_or_default(),
            );
            let _ = fs::write(path, data);
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn is_autostart_enabled() -> bool {
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        let path = to_wide(RUN_KEY_PATH);
        if RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_READ, &mut key) != 0 {
            return false;
        }
        let name = to_wide(APP_VALUE_NAME);
        let mut size: u32 = 0;
        let status = RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut size,
        );
        RegCloseKey(key);
        status == 0 && size > 0
    }
}

pub fn set_autostart(enabled: bool) -> bool {
    unsafe {
        let mut key: HKEY = std::ptr::null_mut();
        let path = to_wide(RUN_KEY_PATH);
        if RegOpenKeyExW(HKEY_CURRENT_USER, path.as_ptr(), 0, KEY_WRITE, &mut key) != 0 {
            return false;
        }
        let name = to_wide(APP_VALUE_NAME);
        let ok = if enabled {
            if let Ok(exe) = env::current_exe() {
                let cmd = format!("\"{}\" --silent", exe.to_string_lossy());
                let wide_cmd = to_wide(&cmd);
                let byte_len = (wide_cmd.len() * 2) as u32;
                RegSetValueExW(
                    key,
                    name.as_ptr(),
                    0,
                    REG_SZ,
                    wide_cmd.as_ptr() as *const u8,
                    byte_len,
                ) == 0
            } else {
                false
            }
        } else {
            let res = RegDeleteValueW(key, name.as_ptr());
            res == 0 || res == 2 // ERROR_FILE_NOT_FOUND
        };
        RegCloseKey(key);
        ok
    }
}

/// Creates a Start Menu shortcut so "Look Away" appears in Windows Search immediately.
pub fn ensure_start_menu_shortcut() {
    let (Some(appdata), Ok(exe)) = (env::var_os("APPDATA"), env::current_exe()) else {
        return;
    };
    let lnk = PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("Look Away.lnk");

    let exe_str = exe.to_string_lossy().replace('\'', "''");
    let work_dir = exe
        .parent()
        .map(|p| p.to_string_lossy().replace('\'', "''"))
        .unwrap_or_default();
    let lnk_str = lnk.to_string_lossy().replace('\'', "''");

    let script = format!(
        "$ws=New-Object -ComObject WScript.Shell; \
         $sc=$ws.CreateShortcut('{lnk}'); \
         if($sc.TargetPath -ne '{exe}'){{ \
           $sc.TargetPath='{exe}'; \
           $sc.WorkingDirectory='{wd}'; \
           $sc.Description='Look Away - 20-20-20 Eye Rule & Screen Time'; \
           $sc.IconLocation='{exe},0'; \
           $sc.Save() \
         }}",
        lnk = lnk_str,
        exe = exe_str,
        wd = work_dir
    );

    let _ = Command::new("powershell")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}
