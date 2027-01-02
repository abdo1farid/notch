// When you leave a playing YouTube page, the video carries on in a small window under the notch.
use std::{env, fs, path::PathBuf, sync::atomic::{AtomicBool, Ordering}, thread, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};
use tao::{dpi::{LogicalSize, PhysicalPosition}, event_loop::{EventLoopProxy, EventLoopWindowTarget}, platform::windows::WindowBuilderExtWindows, window::{Window, WindowBuilder}};
use windows::{
    Media::Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status},
    Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW},
};
use wry::{http::{header::REFERER, HeaderMap, HeaderValue}, WebView, WebViewBuilder, WebViewBuilderExtWindows};

static CLOSED: AtomicBool = AtomicBool::new(false);

fn enabled() -> bool {
    let file = PathBuf::from(env::var_os("APPDATA").unwrap_or_default()).join("Notch").join("tabs.json");
    fs::read_to_string(file).is_ok_and(|t| t.contains("\"+yt\""))
}

fn front_title() -> String {
    let mut text = [0u16; 512];
    let n = unsafe { GetWindowTextW(GetForegroundWindow(), &mut text) }.max(0) as usize;
    String::from_utf16_lossy(&text[..n])
}

/// (title, playing, seconds into the video) of a player session.
fn read(s: &Session) -> windows::core::Result<(String, bool, i64)> {
    let title = s.TryGetMediaPropertiesAsync()?.get()?.Title()?.to_string();
    let playing = s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
    let t = s.GetTimelineProperties()?;
    let mut position = t.Position()?.Duration;
    if playing {
        // the browser reports the position only now and then, so add the time since
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos() as i64 / 100) + 116_444_736_000_000_000;
        position += (now - t.LastUpdatedTime()?.UniversalTime).clamp(0, 36_000_000_000);
    }
    Ok((title, playing, position / 10_000_000))
}

fn session(title: &str) -> Option<Session> {
    let all = Manager::RequestAsync().ok()?.get().ok()?.GetSessions().ok()?;
    all.into_iter().find(|s| read(s).is_ok_and(|r| r.0 == title))
}

/// YouTube doesn't tell Windows the address, so look the title up and take the first result.
fn video_id(title: &str) -> Option<String> {
    let query: String = title.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
    let page = ureq::get(&format!("https://www.youtube.com/results?search_query={query}"))
        .set("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
        .set("Accept-Language", "en")
        .timeout(Duration::from_secs(10))
        .call()
        .ok()?
        .into_string()
        .ok()?;
    let id: String = page.split_once("\"videoId\":\"")?.1.chars().take(11).collect();
    (id.len() == 11 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then_some(id)
}

pub fn watch(proxy: EventLoopProxy<String>) {
    thread::spawn(move || {
        let mut armed = String::new(); // a video you were watching on its page
        let mut away: Option<(String, i64, Instant)> = None; // the one now under the notch
        loop {
            thread::sleep(Duration::from_millis(500));
            let front = front_title();
            if let Some((title, start, since)) = away.clone() {
                let back = front.contains(&title) && front.contains("YouTube");
                if back || CLOSED.swap(false, Ordering::Relaxed) || !enabled() {
                    let _ = proxy.send_event("yt:close".into());
                    if back {
                        if let Some(s) = session(&title) {
                            let at = (start + since.elapsed().as_secs() as i64) * 10_000_000;
                            let _ = s.TryChangePlaybackPositionAsync(at).and_then(|a| a.get());
                            let _ = s.TryPlayAsync().and_then(|a| a.get());
                        }
                    }
                    away = None;
                    armed.clear();
                }
                continue;
            }
            if !enabled() { continue; }
            let Ok(s) = Manager::RequestAsync().and_then(|r| r.get()).and_then(|m| m.GetCurrentSession()) else { continue };
            let Ok((title, playing, at)) = read(&s) else { continue };
            if !playing || title.is_empty() { continue; }
            if front.contains(&title) && front.contains("YouTube") {
                armed = title;
            } else if armed == title && !front.is_empty() && !front.contains(&title) {
                armed.clear();
                if let Some(id) = video_id(&title) {
                    let _ = s.TryPauseAsync().and_then(|a| a.get());
                    CLOSED.store(false, Ordering::Relaxed);
                    let _ = proxy.send_event(format!("yt:open:{id}:{at}"));
                    away = Some((title, at, Instant::now()));
                }
            }
        }
    });
}

pub fn closed() {
    CLOSED.store(true, Ordering::Relaxed);
}

// The webview comes first so that it is dropped before its window.
pub fn open(target: &EventLoopWindowTarget<String>, proxy: EventLoopProxy<String>, browser_args: &str, spec: &str) -> Option<(WebView, Window)> {
    let (id, at) = spec.split_once(':')?;
    let (width, height) = (420.0, 236.0);
    let window = WindowBuilder::new()
        .with_title("Notch player")
        .with_inner_size(LogicalSize::new(width, height))
        .with_decorations(false)
        .with_always_on_top(true)
        .with_focused(false)
        .with_skip_taskbar(true)
        .build(target)
        .ok()?;
    if let Some(m) = window.primary_monitor() {
        let scale = m.scale_factor();
        let x = m.position().x + (m.size().width as i32 - (width * scale) as i32) / 2;
        window.set_outer_position(PhysicalPosition::new(x, m.position().y + (60.0 * scale) as i32));
    }
    // YouTube refuses to play embeds that don't say where they come from
    let mut headers = HeaderMap::new();
    headers.insert(REFERER, HeaderValue::from_static("https://github.com/abdo1farid/notch"));
    let webview = WebViewBuilder::new(&window)
        .with_additional_browser_args(browser_args)
        .with_url_and_headers(format!("https://www.youtube.com/embed/{id}?autoplay=1&start={at}"), headers)
        .with_initialization_script(
            "addEventListener('DOMContentLoaded',()=>{const b=document.createElement('button');b.textContent='\\u00d7';\
             b.style.cssText='position:fixed;top:6px;right:6px;z-index:99999;width:28px;height:28px;border:0;border-radius:50%;background:#000b;color:#fff;font-size:18px;cursor:pointer';\
             b.onclick=()=>window.ipc.postMessage('yt:x');document.body.appendChild(b)})",
        )
        // a web page may only ask to be closed, nothing else
        .with_ipc_handler(move |req| {
            if req.body() == "yt:x" {
                let _ = proxy.send_event("yt:x".into());
            }
        })
        .build()
        .ok()?;
    Some((webview, window))
}
