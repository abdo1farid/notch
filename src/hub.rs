// Tools tab: clipboard history, color picker, send-to-phone QR codes and pinned screenshots.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{os::windows::process::CommandExt, process::Command, path::PathBuf, thread, time::Duration};
use tao::{dpi::LogicalSize, event_loop::{EventLoopProxy, EventLoopWindowTarget}, window::{Window, WindowBuilder}};
use windows::Win32::{System::DataExchange::{GetClipboardSequenceNumber, IsClipboardFormatAvailable}, Foundation::{HWND, POINT}, Graphics::Gdi::{GetDC, GetPixel, ReleaseDC}, UI::{Input::KeyboardAndMouse::GetAsyncKeyState, WindowsAndMessaging::GetCursorPos}};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtWindows};

fn send(proxy: &EventLoopProxy<String>, state: Value) -> bool {
    proxy.send_event(format!("data:{state}")).is_ok()
}

/// The last 15 copied texts. Kept in memory only, never written to disk.
pub fn watch_clipboard(proxy: EventLoopProxy<String>) {
    thread::spawn(move || {
        let mut history: Vec<String> = Vec::new();
        let mut seen = unsafe { GetClipboardSequenceNumber() };
        loop {
            // 8 is CF_DIB, the format of a copied picture
            let now = unsafe { GetClipboardSequenceNumber() };
            if now != seen {
                seen = now;
                if unsafe { IsClipboardFormatAvailable(8) }.is_ok() && !send(&proxy, json!({ "shot": now })) { break; }
            }
            if let Ok(text) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                let text: String = text.chars().take(2000).collect();
                if !text.trim().is_empty() && history.first() != Some(&text) {
                    history.retain(|t| t != &text);
                    history.insert(0, text);
                    history.truncate(15);
                    if !send(&proxy, json!({ "clips": history })) { break; }
                }
            }
            thread::sleep(Duration::from_millis(900));
        }
    });
}

pub fn copy(text: &str) {
    let _ = arboard::Clipboard::new().and_then(|mut c| c.set_text(text));
}

/// Shows the color under the cursor until a left click picks it. Esc cancels.
pub fn pick_color(proxy: EventLoopProxy<String>) {
    thread::spawn(move || unsafe {
        let down = |key: i32| GetAsyncKeyState(key) as u16 & 0x8000 != 0;
        while down(1) { thread::sleep(Duration::from_millis(20)); }
        let screen = GetDC(HWND::default());
        let mut shown = String::new();
        for tick in 0..3000 {
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let c = GetPixel(screen, at.x, at.y).0;
            let hex = format!("#{:02X}{:02X}{:02X}", c & 255, (c >> 8) & 255, (c >> 16) & 255);
            if down(1) {
                copy(&hex);
                send(&proxy, json!({ "picked": hex, "hover": null }));
                ReleaseDC(HWND::default(), screen);
                return;
            }
            if down(0x1B) { break; }
            if tick % 4 == 0 && hex != shown {
                send(&proxy, json!({ "hover": hex }));
                shown = hex;
            }
            thread::sleep(Duration::from_millis(20));
        }
        ReleaseDC(HWND::default(), screen);
        send(&proxy, json!({ "hover": null }));
    });
}

pub fn qr(proxy: &EventLoopProxy<String>, content: &str, note: &str) {
    let svg = qrcode::QrCode::new(content.as_bytes())
        .map(|code| code.render::<qrcode::render::svg::Color>().min_dimensions(160, 160).build())
        .ok();
    send(proxy, json!({ "qr": { "svg": svg, "note": note } }));
}

/// curl ships with Windows. Returns what the server said, or why it could not be reached.
fn curl(fields: &[String], address: &str) -> Result<String, String> {
    let mut command = Command::new("curl");
    command.args(["-sS", "--connect-timeout", "15", "--max-time", "600", "-A", "Notch/1.0"]);
    for field in fields {
        command.args(["-F", field]);
    }
    let out = command
        .arg(address)
        .creation_flags(0x0800_0000)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Tries one temporary host, then another. Both delete the file after about an hour.
fn upload(path: &std::path::Path) -> Result<String, String> {
    // forward slashes keep curl from reading backslashes as escapes
    let file = format!("@\"{}\"", path.display().to_string().replace('\\', "/"));
    let short = |text: String| text.chars().take(70).collect::<String>();

    let fields = ["reqtype=fileupload".into(), "time=1h".into(), format!("fileToUpload={file}")];
    let first = match curl(&fields, "https://litterbox.catbox.moe/resources/internals/api.php") {
        Ok(reply) if reply.starts_with("https://") => return Ok(reply),
        Ok(reply) | Err(reply) => short(reply),
    };

    let second = match curl(&[format!("file={file}")], "https://tmpfiles.org/api/v1/upload") {
        Ok(reply) => {
            let json: Value = serde_json::from_str(&reply).unwrap_or_default();
            if let Some(url) = json["data"]["url"].as_str() {
                // the /dl/ address downloads the file itself instead of a web page
                return Ok(url.replacen("http://", "https://", 1).replacen("tmpfiles.org/", "tmpfiles.org/dl/", 1));
            }
            short(reply)
        }
        Err(why) => short(why),
    };
    Err(format!("Upload failed. 1: {first}  2: {second}"))
}

/// Uploads one file and shows its link as a QR code.
pub fn share(proxy: &EventLoopProxy<String>, path: PathBuf) {
    let proxy = proxy.clone();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    send(&proxy, json!({ "qr": { "svg": null, "note": format!("Uploading {name}…") } }));
    thread::spawn(move || match upload(&path) {
        Ok(link) => qr(&proxy, &link, &format!("{name}: works on any network. Deleted after about 1 hour.")),
        Err(why) => {
            crate::log::line(&why);
            send(&proxy, json!({ "qr": { "svg": null, "note": why } }));
        }
    });
}

/// A small always-on-top window showing the picture that is on the clipboard.
pub fn pin(target: &EventLoopWindowTarget<String>, browser_args: &str) -> Option<(WebView, Window)> {
    // another program may still be holding the clipboard, so try a few times
    let image = (0..10).find_map(|_| {
        arboard::Clipboard::new().and_then(|mut c| c.get_image()).ok().or_else(|| {
            thread::sleep(Duration::from_millis(80));
            None
        })
    })?;
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, image.width as u32, image.height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.write_header().ok()?.write_image_data(&image.bytes).ok()?;
    }
    let fit = (640.0 / image.width as f64).min(420.0 / image.height as f64).min(1.0);
    let window = WindowBuilder::new()
        .with_title("Pinned screenshot")
        .with_inner_size(LogicalSize::new((image.width as f64 * fit).max(160.0), (image.height as f64 * fit).max(100.0)))
        .with_always_on_top(true)
        .build(target)
        .ok()?;
    let webview = WebViewBuilder::new(&window)
        .with_additional_browser_args(browser_args)
        .with_initialization_script(&format!("window.PIN='data:image/png;base64,{}'", STANDARD.encode(png)))
        .with_html("<body style='margin:0;background:#111'><img style='width:100vw;height:100vh;object-fit:contain'><script>document.querySelector('img').src=window.PIN</script>")
        .build()
        .ok()?;
    Some((webview, window))
}
