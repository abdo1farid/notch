// Hides the notch over full-screen videos and games; the top edge of the screen brings it back.
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
    UI::WindowsAndMessaging::*,
};

/// Called a few times a second. `revealed` remembers that the mouse called the notch back.
pub fn update(notch: HWND, scale: f64, revealed: &mut bool) {
    unsafe {
        let screen = MonitorFromWindow(notch, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(screen, &mut info).as_bool() {
            return;
        }
        let m = info.rcMonitor;

        // Is the window in front covering this whole screen?
        let front = GetForegroundWindow();
        let mut r = RECT::default();
        let mut class = [0u16; 32];
        let len = GetClassNameW(front, &mut class).max(0) as usize;
        let desktop = matches!(String::from_utf16_lossy(&class[..len]).as_str(), "Progman" | "WorkerW");
        let style = GetWindowLongPtrW(front, GWL_STYLE) as u32;
        // a maximized window with a title bar is not full screen
        let maximized = style & WS_MAXIMIZE.0 != 0 && style & WS_CAPTION.0 == WS_CAPTION.0;
        let full = front != notch
            && !desktop
            && !maximized
            && MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST) == screen
            && GetWindowRect(front, &mut r).is_ok()
            && r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom;

        let mut mouse = POINT::default();
        let _ = GetCursorPos(&mut mouse);
        let from_middle = (mouse.x - (m.left + m.right) / 2).abs() as f64;
        if !full {
            *revealed = false;
        } else if mouse.y <= m.top + 2 && from_middle < 220.0 * scale {
            *revealed = true;
        } else if from_middle > 310.0 * scale || (mouse.y - m.top) as f64 > 440.0 * scale {
            *revealed = false; // the mouse moved away
        }

        let show = !full || *revealed;
        if show != IsWindowVisible(notch).as_bool() {
            let _ = ShowWindow(notch, if show { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
    }
}
