// Which screen edge the notch lives on.
use std::{env, fs, path::PathBuf, sync::atomic::{AtomicU8, Ordering}};
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
    UI::WindowsAndMessaging::{SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE},
};

const NAMES: [&str; 4] = ["top", "bottom", "left", "right"];
static EDGE: AtomicU8 = AtomicU8::new(0);
const W: f64 = 600.0;
const H: f64 = 430.0;

fn file() -> PathBuf {
    PathBuf::from(env::var_os("APPDATA").unwrap_or_default()).join("Notch").join("position.txt")
}

/// `cmd` is "load" or an edge name. Moves the window and returns the edge in use.
pub fn set(hwnd: HWND, scale: f64, cmd: &str) -> &'static str {
    let wanted = if cmd == "load" { fs::read_to_string(file()).unwrap_or_default() } else { cmd.to_string() };
    let edge = NAMES.iter().position(|n| *n == wanted).unwrap_or(0);
    EDGE.store(edge as u8, Ordering::Relaxed);
    if cmd != "load" {
        let _ = fs::create_dir_all(file().parent().unwrap());
        let _ = fs::write(file(), NAMES[edge]);
    }
    unsafe {
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info).as_bool() {
            let m = info.rcWork; // leaves the taskbar free
            let (w, h) = ((W * scale) as i32, (H * scale) as i32);
            let (cx, cy) = ((m.left + m.right - w) / 2, (m.top + m.bottom - h) / 2);
            let (x, y) = match edge {
                1 => (cx, m.bottom - h),
                2 => (m.left, cy),
                3 => (m.right - w, cy),
                _ => (cx, m.top),
            };
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h + 1, SWP_NOACTIVATE);
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, w, h, SWP_NOACTIVATE);
        }
    }
    NAMES[edge]
}

/// The clickable rectangle (left, top, right, bottom) for a notch of this size.
pub fn region(w: f64, h: f64) -> (f64, f64, f64, f64) {
    let (x, y) = ((W - w) / 2.0, (H - h) / 2.0);
    match EDGE.load(Ordering::Relaxed) {
        1 => (x, H - h, x + w, H),
        2 => (0.0, y, w, y + h),
        3 => (W - w, y, W, y + h),
        _ => (x, 0.0, x + w, h),
    }
}

/// How far the mouse is from the notch's edge, and from the middle of that edge.
pub fn from_edge(x: i32, y: i32, m: RECT) -> (f64, f64) {
    let across = (x - (m.left + m.right) / 2).abs();
    let down = (y - (m.top + m.bottom) / 2).abs();
    let (depth, along) = match EDGE.load(Ordering::Relaxed) {
        1 => (m.bottom - 1 - y, across),
        2 => (x - m.left, down),
        3 => (m.right - 1 - x, down),
        _ => (y - m.top, across),
    };
    (depth as f64, along as f64)
}
