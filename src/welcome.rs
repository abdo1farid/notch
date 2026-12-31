// The welcome bubble after an update, and the "What's new" window in the middle of the screen.
use serde_json::json;
use std::{env, fs, path::PathBuf};
use tao::{
    dpi::{LogicalSize, PhysicalPosition},
    event_loop::{EventLoopProxy, EventLoopWindowTarget},
    platform::windows::WindowBuilderExtWindows,
    window::{Window, WindowBuilder},
};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtWindows};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn seen_file() -> PathBuf {
    PathBuf::from(env::var_os("APPDATA").unwrap_or_default()).join("Notch").join("version.txt")
}

/// True until the notes for this version have been opened.
pub fn unread() -> bool {
    fs::read_to_string(seen_file()).map_or(true, |seen| seen != VERSION)
}

pub fn mark_read() {
    let file = seen_file();
    let _ = fs::create_dir_all(file.parent().unwrap());
    let _ = fs::write(file, VERSION);
}

fn notes() -> String {
    json!(include_str!("../whatsnew.txt").lines().filter(|l| !l.trim().is_empty()).collect::<Vec<_>>()).to_string()
}

// The webview comes first so that it is dropped before its window.
pub fn popup(target: &EventLoopWindowTarget<String>, proxy: EventLoopProxy<String>, browser_args: &str) -> Option<(WebView, Window)> {
    let (width, height) = (460.0, 480.0);
    let window = WindowBuilder::new()
        .with_title("What's new in Notch")
        .with_inner_size(LogicalSize::new(width, height))
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top(true)
        .with_resizable(false)
        .with_undecorated_shadow(false)
        .build(target)
        .ok()?;
    if let Some(m) = window.primary_monitor() {
        let scale = m.scale_factor();
        window.set_outer_position(PhysicalPosition::new(
            m.position().x + (m.size().width as i32 - (width * scale) as i32) / 2,
            m.position().y + (m.size().height as i32 - (height * scale) as i32) / 2,
        ));
    }
    let page = include_str!("whatsnew.html")
        .replace("__VERSION__", VERSION)
        .replace("__NOTES__", &notes());
    let webview = WebViewBuilder::new(&window)
        .with_transparent(true)
        // both windows must start WebView2 with the same options
        .with_additional_browser_args(browser_args)
        .with_html(page)
        .with_ipc_handler(move |_| {
            let _ = proxy.send_event("popup:close".into());
        })
        .build()
        .ok()?;
    Some((webview, window))
}

/// A normal window with a title bar, so it can be moved and closed like any other.
pub fn settings(target: &EventLoopWindowTarget<String>, proxy: EventLoopProxy<String>, browser_args: &str) -> Option<(WebView, Window)> {
    let window = WindowBuilder::new()
        .with_title("Notch settings")
        .with_window_icon(tao::window::Icon::from_rgba(include_bytes!("../logo.rgba").to_vec(), 64, 64).ok())
        .with_theme(Some(tao::window::Theme::Dark))
        .with_inner_size(LogicalSize::new(680.0, 440.0))
        .with_resizable(false)
        .build(target)
        .ok()?;
    // only hand the page a theme that is valid JSON
    let theme = fs::read(seen_file().with_file_name("theme.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .map_or_else(|| "{}".to_string(), |v| v.to_string());
    let page = include_str!("settings.html")
        .replace("__VERSION__", VERSION)
        .replace("__TABS__", &std::fs::read_to_string(seen_file().with_file_name("tabs.json")).ok().filter(|t| serde_json::from_str::<Vec<String>>(t).is_ok()).unwrap_or_else(|| "[]".into()))
        .replace("__STARTUP__", &crate::startup::enabled().to_string())
        .replace("__NOTES__", &notes())
        .replace("__THEME__", &theme);
    let webview = WebViewBuilder::new(&window)
        .with_additional_browser_args(browser_args)
        .with_html(page)
        .with_ipc_handler(move |req| {
            let _ = proxy.send_event(req.body().clone());
        })
        .build()
        .ok()?;
    Some((webview, window))
}
