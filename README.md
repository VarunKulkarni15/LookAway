# Look Away

A small Windows 20-20-20 eye break reminder and screen time tracker written in Rust.

## What it does
- Shows a small always-on-top card in the top-left corner after 20 minutes of active use. It stays there until you click it, then counts down 20 seconds and closes with a soft chime.
- Uses `WS_EX_NOACTIVATE` and `WM_MOUSEACTIVATE` so it does not steal focus or controls from games like Minecraft Bedrock (Flarial Client).
- Tracks foreground app time only when there is recent mouse or keyboard input. Background tabs and ignored launchers (like `flarial.launcher`) are not counted as screen time.
- Detects background audio sessions (Spotify, media players) separately via Windows Core Audio so listening time does not inflate screen time.
- Pulls native high-res Windows app icons (`SHIL_JUMBO`) with simple letter fallbacks when an app has no icon.
- Saves daily logs locally in `%APPDATA%\LookAway202020\logs\YYYY-MM-DD.json` and auto-starts silently on login.

## Build
```powershell
cargo build --release
```

## Run
```powershell
.\target\release\look-away.exe            # open dashboard + start tracking
.\target\release\look-away.exe --silent   # background tray and overlay only
.\target\release\look-away.exe --show-now # show the break card right away
.\target\release\look-away.exe --preview  # render overlay state PNGs
```
