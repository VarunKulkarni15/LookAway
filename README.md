# Look Away

A lightweight, native Windows **20-20-20 Eye Rule & Digital Wellbeing** desktop app built in **Rust** (`~1 MB` standalone binary, minimal RAM/CPU overhead while gaming).

## Features
- **Top-Left Cloud Porcelain Overlay** — Compact, non-blocking, always-on-top break reminder rendered with `tiny-skia` + `UpdateLayeredWindow`. Uses `WS_EX_NOACTIVATE` and `WM_MOUSEACTIVATE => MA_NOACTIVATE` so it never steals focus or hijacks controls from fullscreen/borderless games like Minecraft Bedrock (Flarial Client).
  - Stays on screen until you click **Start break** (or **5m later** to snooze).
  - Counts down smoothly with a live progress bar, plays a gentle synthesized chime when finished, fades out, and resets the timer.
- **Smart Local Screen-Time Tracking**
  - Counts **focused + active** usage only (`GetForegroundWindow` + `GetLastInputInfo`).
  - Tracks **Spotify / media players outputting sound in the background** separately as **Background Audio** (via Windows Core Audio `IAudioSessionManager2` + `IAudioMeterInformation`), never inflating screen time.
  - Ignores background launchers (`flarial.launcher`, etc. — customizable in **Settings**).
  - Records daily **first mouse used**, **first app opened**, **desktop opens / wake sessions**, **hourly timeline**, and **per-app eye breaks**.
  - Stored locally in `%APPDATA%\LookAway202020\logs\YYYY-MM-DD.json`.
- **High-Resolution Native Icons** — Extracts `256×256` jumbo Windows shell icons (`SHIL_JUMBO`) with clean rounded monogram fallbacks when unavailable.
- **Desktop Wellbeing Dashboard** — Four live views (*Overview*, *Apps & Usage* with clickable weekly drill-down, *Weekly Trends* with smart `TODAY` / `N-DAY AVERAGE` / `7-DAY AVERAGE` scaling, and *Settings*).
- **Auto-Start & System Tray** — Starts silently on boot (`--silent`) via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` with a matching **Rest Lid** tray icon.

## Build & Run
```powershell
cargo build --release
```
- Run normally (opens dashboard + background tracker): `.\target\release\look-away.exe`
- Run silently (background tray + overlay only): `.\target\release\look-away.exe --silent`
- Show overlay immediately for testing: `.\target\release\look-away.exe --show-now`
- Render overlay preview PNGs: `.\target\release\look-away.exe --preview`
