# Notch for Windows

A glass notch for your Windows desktop, written in Rust.

![Music player](docs/music.png)

## Features
- Music player with album art, seeking and volume
- Notifications, to-do list, reminders and focus timer
- System rings, calendar, file shelf and quick controls
- Themes, custom photo, and automatic updates

| Controls | System |
| --- | --- |
| ![Controls](docs/controls.png) | ![System](docs/system.png) |

![Focus timer](docs/timer.png)

## Install
Download `notch.exe` from **Releases** and run it. It is not code-signed yet, so Windows may warn you or block it.

## Build
```
cargo build --release
```
Needs Windows 10 or 11 with the WebView2 runtime.
