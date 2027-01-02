#![windows_subsystem = "windows"]

use base64::{engine::general_purpose::STANDARD, Engine};
mod fullscreen;
mod extras;
mod find;
mod hub;
mod icon;
mod log;
mod place;
mod shelf;
mod startup;
mod tools;
mod system;
mod welcome;
mod youtube;
mod update;

use serde_json::{json, Value};
use std::{thread, time::Duration};
use sysinfo::{Disks, Networks, System};
use windows::Media::MediaPlaybackAutoRepeatMode;
use tao::{
    dpi::{LogicalSize, PhysicalPosition},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    platform::windows::{WindowBuilderExtWindows, WindowExtWindows},
    window::WindowBuilder,
};
use windows::{
    Devices::Radios::{Radio, RadioKind, RadioState},
    Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as Media,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    UI::Notifications::{KnownNotificationBindings, Management::UserNotificationListener, NotificationKinds},
    Storage::Streams::DataReader,
    Win32::{
        UI::Input::KeyboardAndMouse::{keybd_event, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP},
        Foundation::HWND,
        Graphics::Gdi::{CreateRectRgn, SetWindowRgn},
        UI::WindowsAndMessaging::*,
        UI::Shell::{DefSubclassProc, SetWindowSubclass},
        Foundation::{LPARAM, LRESULT, WPARAM},
        System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
    },
};
use wry::{DragDropEvent, WebViewBuilder, WebViewBuilderExtWindows};

const W: f64 = 600.0;
const H: f64 = 430.0;

fn artwork(stream: windows::Storage::Streams::IRandomAccessStreamReference) -> windows::core::Result<String> {
    let s = stream.OpenReadAsync()?.get()?;
    let size = s.Size()? as u32;
    if size == 0 {
        return Ok(String::new()); // empty picture: the page uses its backup
    }
    let kind = s.ContentType()?.to_string();
    let kind = if kind.starts_with("image/") { kind } else { "image/png".into() };
    let reader = DataReader::CreateDataReader(&s)?;
    reader.LoadAsync(size)?.get()?;
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(format!("data:{};base64,{}", kind, STANDARD.encode(bytes)))
}

fn media(manager: &Media, cache: &mut (String, Value, u32)) -> windows::core::Result<Value> {
    let s = manager.GetCurrentSession()?;
    let p = s.TryGetMediaPropertiesAsync()?.get()?;
    let t = s.GetTimelineProperties()?;
    // Read the cover on a new song, and again now and then: some players add it late.
    let key = format!("{}|{}", p.Title()?, p.Artist()?);
    if key != cache.0 {
        cache.2 = 0;
    }
    cache.2 = cache.2.saturating_add(1);
    // right away, then a few more times in case the player is late with the picture
    if [2, 5, 11, 26, 51].contains(&cache.2) {
        cache.1 = match p.Thumbnail().and_then(artwork) {
            Ok(src) => json!({ "src": src }),
            Err(e) => json!({ "err": format!("{:?} {}", e.code(), e.message()) }),
        };
        cache.0 = key;
    }
    Ok(json!({
        "art": cache.1["src"],
        "artError": cache.1["err"],
        "pos": t.Position()?.Duration / 10_000_000,
        "len": t.EndTime()?.Duration / 10_000_000,
        "album": p.AlbumTitle()?.to_string(),
        "app": s.SourceAppUserModelId()?.to_string(),
        "shuffle": s.GetPlaybackInfo()?.IsShuffleActive().and_then(|r| r.Value()).unwrap_or(false),
        "repeat": s.GetPlaybackInfo()?.AutoRepeatMode().and_then(|r| r.Value()).map_or(false, |m| m != MediaPlaybackAutoRepeatMode::None),
        "title": p.Title()?.to_string(),
        "artist": p.Artist()?.to_string(),
        "playing": s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing
    }))
}

fn notifications() -> windows::core::Result<Vec<Value>> {
    let l = UserNotificationListener::Current()?;
    let list = l.GetNotificationsAsync(NotificationKinds::Toast)?.get()?;
    let mut out = Vec::new();
    for n in list {
        let read = || -> windows::core::Result<Value> {
            let app = n.AppInfo()?.DisplayInfo()?.DisplayName()?.to_string();
            let binding = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
            let mut text = Vec::new();
            for t in binding.GetTextElements()? {
                text.push(t.Text()?.to_string());
            }
            let time = n.CreationTime()?.UniversalTime / 10_000 - 11_644_473_600_000;
            Ok(json!({ "time": time, "id": n.Id()?, "aumid": n.AppInfo().and_then(|a| a.AppUserModelId()).map(|s| s.to_string()).ok(), "app": app, "text": text.join(" – ") }))
        };
        if let Ok(v) = read() {
            out.push(v);
        }
    }
    out.reverse();
    Ok(out)
}

fn radios(toggle: Option<RadioKind>) -> windows::core::Result<Value> {
    let mut out = json!({});
    for r in Radio::GetRadiosAsync()?.get()? {
        let kind = r.Kind()?;
        let mut on = r.State()? == RadioState::On;
        if toggle == Some(kind) {
            Radio::RequestAccessAsync()?.get()?;
            r.SetStateAsync(if on { RadioState::Off } else { RadioState::On })?.get()?;
            on = !on;
        }
        if kind == RadioKind::WiFi { out["wifi"] = json!(on); }
        if kind == RadioKind::Bluetooth { out["bt"] = json!(on); }
    }
    Ok(out)
}

fn action(cmd: &str) -> windows::core::Result<()> {
    if let Some(value) = cmd.strip_prefix("vol:") {
        system::set_volume(value.parse().unwrap_or(50));
    }
    if let Some(value) = cmd.strip_prefix("bright:") {
        system::set_brightness(value.parse().unwrap_or(50));
    }
    if let Some(value) = cmd.strip_prefix("seek:") {
        let ticks = value.parse::<i64>().unwrap_or(0) * 10_000_000;
        Media::RequestAsync()?.get()?.GetCurrentSession()?.TryChangePlaybackPositionAsync(ticks)?.get()?;
    }
    if cmd == "clearnotes" {
        UserNotificationListener::Current()?.ClearNotifications()?;
    }
    if let Some(id) = cmd.strip_prefix("dismiss:") {
        UserNotificationListener::Current()?.RemoveNotification(id.parse().unwrap_or(0))?;
    }
    if cmd == "shuffle" || cmd == "repeat" {
        let s = Media::RequestAsync()?.get()?.GetCurrentSession()?;
        let info = s.GetPlaybackInfo()?;
        if cmd == "shuffle" {
            let on = info.IsShuffleActive().and_then(|r| r.Value()).unwrap_or(false);
            s.TryChangeShuffleActiveAsync(!on)?.get()?;
        } else {
            let mode = info.AutoRepeatMode().and_then(|r| r.Value()).unwrap_or(MediaPlaybackAutoRepeatMode::None);
            let next = if mode == MediaPlaybackAutoRepeatMode::None { MediaPlaybackAutoRepeatMode::List } else { MediaPlaybackAutoRepeatMode::None };
            s.TryChangeAutoRepeatModeAsync(next)?.get()?;
        }
    }
    match cmd {
        "dark" => system::toggle_dark(),
        "focusmode" => {
            let _ = std::process::Command::new("explorer").arg("ms-settings:quiethours").spawn();
        }
        "cast" => {
            let _ = std::process::Command::new("explorer").arg("ms-settings-connectabledevices:devicediscovery").spawn();
        }
        "wifi" => { radios(Some(RadioKind::WiFi))?; }
        "bt" => { radios(Some(RadioKind::Bluetooth))?; }
        "play" | "next" | "prev" => {
            let s = Media::RequestAsync()?.get()?.GetCurrentSession()?;
            match cmd {
                "play" => s.TryTogglePlayPauseAsync()?.get()?,
                "next" => s.TrySkipNextAsync()?.get()?,
                _ => s.TrySkipPreviousAsync()?.get()?,
            };
        }
        "volup" | "voldown" | "mute" => {
            // Same as pressing the keyboard's volume keys.
            let key = match cmd { "volup" => 0xAF, "voldown" => 0xAE, _ => 0xAD };
            unsafe {
                keybd_event(key, 0, KEYBD_EVENT_FLAGS(0), 0);
                keybd_event(key, 0, KEYEVENTF_KEYUP, 0);
            }
        }
        "shot" => {
            let _ = std::process::Command::new("explorer").arg("ms-screenclip:").spawn();
        }
        "lock" => {
            let _ = std::process::Command::new("rundll32").arg("user32.dll,LockWorkStation").spawn();
        }
        "tasks" => {
            // "start" lets Task Manager elevate itself if it needs to
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("cmd").args(["/c", "start", "", "taskmgr"]).creation_flags(0x0800_0000).spawn();
        }
        "display" | "sound" | "nightlight" | "batterysaver" | "network" | "bluetooth" | "powersleep" => {
            let _ = std::process::Command::new("explorer").arg(format!("ms-settings:{cmd}")).spawn();
        }
        _ => {}
    }
    Ok(())
}

// Windows may still try to draw a title bar, so refuse every message that would create one.
unsafe extern "system" fn no_frame(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    match msg {
        WM_NCCALCSIZE if w.0 != 0 => return LRESULT(0), // the page fills the whole window
        WM_NCPAINT => return LRESULT(0),
        WM_NCACTIVATE => return LRESULT(1),
        WM_STYLECHANGING if w.0 as i32 == GWL_STYLE.0 => {
            let style = &mut *(l.0 as *mut STYLESTRUCT);
            style.styleNew &= !(WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0;
            style.styleNew |= WS_POPUP.0;
        }
        _ => {}
    }
    DefSubclassProc(hwnd, msg, w, l)
}

// The notch never takes focus, except while you type in it.
fn typing(hwnd: HWND, on: bool) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let ex = if on { ex & !WS_EX_NOACTIVATE.0 } else { ex | WS_EX_NOACTIVATE.0 };
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
        if on {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

const BROWSER_ARGS: &str = "--autoplay-policy=no-user-gesture-required --disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --in-process-gpu --renderer-process-limit=1 --disable-extensions --disable-background-networking --js-flags=--max-old-space-size=64";

fn send_calendar(proxy: &tao::event_loop::EventLoopProxy<String>) {
    let state = match extras::calendar() {
        Some(Ok(text)) => json!({ "ics": text, "calendarError": null }),
        Some(Err(why)) => json!({ "calendarError": why }),
        None => json!({ "ics": null, "calendarError": null }),
    };
    let status = match (state["calendarError"].as_str(), state["ics"].as_str()) {
        (Some(why), _) => why.to_string(),
        (_, Some(text)) => format!("Connected. {} events found in this calendar.", text.matches("BEGIN:VEVENT").count()),
        _ => "Not connected.".to_string(),
    };
    let _ = proxy.send_event(format!("data:{state}"));
    let _ = proxy.send_event(format!("calstatus:{status}"));
}

fn every(proxy: tao::event_loop::EventLoopProxy<String>, secs: u64, mut read: impl FnMut() -> Value + Send + 'static) {
    thread::spawn(move || loop {
        if proxy.send_event(format!("data:{}", read())).is_err() {
            break;
        }
        thread::sleep(Duration::from_secs(secs));
    });
}

/// The logo of every app that has a notification, read once per app.
fn app_logos(logos: &mut std::collections::HashMap<String, String>) -> windows::core::Result<()> {
    use windows::{core::Interface, Foundation::Size, Storage::Streams::IRandomAccessStreamReference};
    let list = UserNotificationListener::Current()?.GetNotificationsAsync(NotificationKinds::Toast)?.get()?;
    for n in list {
        let Ok(info) = n.AppInfo().and_then(|a| a.DisplayInfo()) else { continue };
        let Ok(name) = info.DisplayName().map(|s| s.to_string()) else { continue };
        if !logos.contains_key(&name) {
            // the Start menu icon works for nearly every app; the notification's own logo is the fallback
            let shell = n
                .AppInfo()
                .and_then(|a| a.AppUserModelId())
                .ok()
                .and_then(|id| icon::pixels(&id.to_string()))
                .map(|p| format!("raw:{}", STANDARD.encode(p)));
            let logo = shell.or_else(|| {
                info.GetLogo(Size { Width: 64.0, Height: 64.0 })
                    .and_then(|r| r.cast::<IRandomAccessStreamReference>())
                    .and_then(artwork)
                    .ok()
                    .filter(|s| !s.is_empty())
            });
            match logo {
                Some(logo) => {
                    logos.insert(name, logo);
                }
                None => log::line(&format!("no icon found for {name}")),
            }
        }
    }
    Ok(())
}

fn main() {
    log::start();
    let event_loop = EventLoopBuilder::<String>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title("Notch")
        .with_inner_size(LogicalSize::new(W, H))
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top(true)
        .with_resizable(false)
        .with_skip_taskbar(true)
        .with_undecorated_shadow(false)
        .build(&event_loop)
        .expect("window");

    let scale = window.scale_factor();
    if let Some(m) = window.primary_monitor() {
        let x = m.position().x + (m.size().width as i32 - (W * scale) as i32) / 2;
        window.set_outer_position(PhysicalPosition::new(x, m.position().y));
    }

    // Clip the window to the notch so the rest of the desktop stays clickable.
    let hwnd = HWND(window.hwnd() as _);
    let clip = move |w: f64, h: f64| unsafe {
        let px = |v: f64| (v * scale) as i32;
        let (a, b, c, d) = place::region(w, h);
        SetWindowRgn(hwnd, CreateRectRgn(px(a), px(b), px(c), px(d)), true);
    };
    clip(260.0, 58.0);

    // A bare popup: no frame or title bar, hidden from Alt+Tab, never takes focus, always on top.
    let pin = move || unsafe {
        let visible = GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_VISIBLE.0 as isize;
        let style = (WS_POPUP | WS_CLIPCHILDREN | WS_CLIPSIBLINGS).0 as isize | visible;
        let mut flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        if GetWindowLongPtrW(hwnd, GWL_STYLE) != style {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let ex = (ex | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) & !WS_EX_APPWINDOW.0;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
            flags |= SWP_FRAMECHANGED;
        }
        let _ = SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
    };
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(no_frame), 1, 0);
    }
    pin();

    let ipc = event_loop.create_proxy();
    let drops = event_loop.create_proxy();
    let webview = WebViewBuilder::new(&window)
        // trim WebView2: one page process, GPU work in the same process, no unused services
        .with_additional_browser_args(BROWSER_ARGS)
        .with_drag_drop_handler(move |event| {
            let message = match event {
                DragDropEvent::Enter { .. } => "drag:true".to_string(),
                DragDropEvent::Leave => "drag:false".to_string(),
                DragDropEvent::Drop { paths, .. } => format!("shelf:add:{}", json!(paths)),
                _ => return true,
            };
            let _ = drops.send_event(message);
            true // don't let the page navigate to the dropped file
        })
        .with_transparent(true)
        .with_html(include_str!("ui.html"))
        .with_ipc_handler(move |req| {
            let _ = ipc.send_event(req.body().clone());
        })
        .build()
        .expect("webview (is WebView2 installed?)");

    let data = event_loop.create_proxy();
    thread::spawn(move || {
        // waiting for permission must not hold back the first reading
        thread::spawn(|| {
            let _ = UserNotificationListener::Current().and_then(|l| l.RequestAccessAsync()?.get());
        });
        let mut sys = System::new();
        let mut nets = Networks::new_with_refreshed_list();
        let mut since = std::time::Instant::now();
        loop {
            sys.refresh_cpu_usage();
            sys.refresh_memory();
            let disks: Vec<Value> = Disks::new_with_refreshed_list().iter().map(|d| json!({
                "name": d.mount_point().to_string_lossy(),
                "used": d.total_space() - d.available_space(),
                "total": d.total_space()
            })).collect();
            let mut p = SYSTEM_POWER_STATUS::default();
            let ok = unsafe { GetSystemPowerStatus(&mut p) }.is_ok();
            nets.refresh();
            let secs = since.elapsed().as_secs_f64().max(0.1);
            since = std::time::Instant::now();
            let (down, up) = nets.iter().fold((0, 0), |(a, b), (_, n)| (a + n.received(), b + n.transmitted()));
            let state = json!({
                "speed": [down as f64 / secs, up as f64 / secs],
                "cpu": sys.global_cpu_usage(),
                "mem": [sys.used_memory(), sys.total_memory()],
                "disks": disks,
                "battery": if ok && p.BatteryLifePercent <= 100 { json!(p.BatteryLifePercent) } else { Value::Null },
                "charging": ok && p.ACLineStatus == 1,
                "vol": system::volume()
            });
            if data.send_event(format!("data:{state}")).is_err() {
                break;
            }
            thread::sleep(Duration::from_secs(2));
        }
    });

    // Each source has its own thread: if one gets stuck, the others keep coming.
    every(event_loop.create_proxy(), 2, || json!({ "notes": notifications().ok() }));
    every(event_loop.create_proxy(), 3, || json!({ "radios": radios(None).ok() }));
    every(event_loop.create_proxy(), 5, || json!({ "net": system::network() }));
    every(event_loop.create_proxy(), 30, || json!({ "bright": system::brightness() }));
    let mut logos = std::collections::HashMap::new();
    every(event_loop.create_proxy(), 4, move || {
        let _ = app_logos(&mut logos);
        json!({ "logos": logos })
    });

    // The player has its own quick loop, so slow system checks never delay it.
    let player = event_loop.create_proxy();
    thread::spawn(move || {
        let mut cache = (String::new(), Value::Null, 0);
        let mut last = String::new();
        for tick in 0u32.. {
            let now = Media::RequestAsync().and_then(|r| r.get()).and_then(|m| media(&m, &mut cache)).unwrap_or(Value::Null).to_string();
            // only send changes (the cover is large), plus a refresh every few seconds
            if now != last || tick % 10 == 0 {
                if player.send_event(format!("media:{now}")).is_err() {
                    break;
                }
                last = now;
            }
            thread::sleep(Duration::from_millis(250));
        }
    });

    // Look for a new version at start, then every minute while running.
    let checker = event_loop.create_proxy();
    thread::spawn(move || loop {
        if let Some(version) = update::check() {
            let _ = checker.send_event(format!("data:{}", json!({ "update": version })));
        }
        thread::sleep(Duration::from_secs(60));
    });
    let updater = event_loop.create_proxy();

    let ticker = event_loop.create_proxy();
    thread::spawn(move || {
        while ticker.send_event("tick".into()).is_ok() {
            thread::sleep(Duration::from_millis(300));
        }
    });
    let mut revealed = false;

    // Read these once: asking every second would be slow.
    let once = event_loop.create_proxy();
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(2));
        let state = json!({ "bright": system::brightness(), "dark": system::is_dark() });
        let _ = once.send_event(format!("data:{state}"));
    });

    let popups = event_loop.create_proxy();
    youtube::watch(event_loop.create_proxy());
    let mut video: Option<(wry::WebView, tao::window::Window)> = None;
    // tell the eyes where the mouse is, only when it moves
    let mouse = event_loop.create_proxy();
    thread::spawn(move || {
        let mut last = (0, 0);
        loop {
            let mut at = windows::Win32::Foundation::POINT::default();
            let _ = unsafe { GetCursorPos(&mut at) };
            if (at.x, at.y) != last {
                last = (at.x, at.y);
                if mouse.send_event(format!("cursor:{},{}", at.x, at.y)).is_err() {
                    break;
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
    });
    hub::watch_clipboard(event_loop.create_proxy());
    let mut pins: Vec<(wry::WebView, tao::window::Window)> = Vec::new();
    let mut popup: Option<(wry::WebView, tao::window::Window)> = None;
    let mut settings: Option<(wry::WebView, tao::window::Window)> = None;

    // Calendar every 5 minutes, graphics card every few seconds.
    let feed = event_loop.create_proxy();
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        let mut has_gpu = true;
        for tick in 0u64.. {
            if tick % 10 == 0 {
                send_calendar(&feed);
            }
            if has_gpu {
                let gpu = extras::gpu();
                has_gpu = gpu.is_some();
                let _ = feed.send_event(format!("data:{}", json!({ "gpu": gpu })));
            }
            thread::sleep(Duration::from_secs(3));
        }
    });

    event_loop.run(move |event, target, flow| {
        *flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(msg) => {
                log::message(&msg);
                if let Some(json) = msg.strip_prefix("data:") {
                    // ask the page to report back, so a failure is written down
                    let script = format!("try{{update({json});'ok'}}catch(e){{String(e&&e.stack||e)}}");
                    let sent = webview.evaluate_script_with_callback(&script, |reply| log::line(&format!("page: {reply}")));
                    if let Err(e) = sent {
                        log::line(&format!("could not reach the page: {e}"));
                    }
                } else if let Some(json) = msg.strip_prefix("media:") {
                    let _ = webview.evaluate_script(&format!("onMedia({json})"));
                } else if let Some(size) = msg.strip_prefix("clip:") {
                    let v: Vec<f64> = size.split(',').filter_map(|n| n.parse().ok()).collect();
                    if v.len() == 2 { clip(v[0], v[1]); }
                    // exact rectangle measured by the page
                    if v.len() == 4 {
                        let px = |n: f64| (n * scale).round() as i32;
                        unsafe { SetWindowRgn(hwnd, CreateRectRgn(px(v[0]), px(v[1]), px(v[2]), px(v[3])), true); }
                    }
                } else if let Some((kind, cmd)) = msg.split_once(':').filter(|(k, _)| matches!(*k, "theme" | "todo" | "remind" | "script" | "tabs" | "note" | "color")) {
                    let dir = std::path::PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Notch");
                    let file = dir.join(format!("{kind}.json"));
                    if let Some(saved) = cmd.strip_prefix("save:") {
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::fs::write(file, saved);
                        // a theme picked in Settings shows on the notch right away
                        if (kind == "theme" || kind == "tabs") && serde_json::from_str::<Value>(saved).is_ok() {
                            let _ = webview.evaluate_script(&format!("load_{kind}({saved})"));
                        }
                    } else if let Some(saved) = std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
                        let _ = webview.evaluate_script(&format!("load_{kind}({saved})"));
                    }
                } else if let Some(on) = msg.strip_prefix("focus:") {
                    typing(hwnd, on == "true");
                    if on == "true" {
                        let _ = webview.focus();
                    }
                } else if msg == "shelf:browse" {
                    let picked = popups.clone();
                    thread::spawn(move || {
                        if let Some(files) = rfd::FileDialog::new().pick_files() {
                            let _ = picked.send_event(format!("shelf:add:{}", json!(files)));
                        }
                    });
                } else if let Some(cmd) = msg.strip_prefix("shelf:") {
                    let files = shelf::handle(cmd);
                    let _ = webview.evaluate_script(&format!("update({})", json!({ "shelf": files })));
                } else if let Some(on) = msg.strip_prefix("drag:") {
                    let _ = webview.evaluate_script(&format!("dragging({})", on == "true"));
                } else if msg == "tick" {
                    pin(); // stay on top
                    fullscreen::update(hwnd, scale, &mut revealed);
                } else if let Some(on) = msg.strip_prefix("awake:") {
                    // must run on a thread that stays alive, so it lives here
                    use windows::Win32::System::Power::*;
                    let extra = if on == "true" { ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED } else { EXECUTION_STATE(0) };
                    unsafe {
                        SetThreadExecutionState(ES_CONTINUOUS | extra);
                    }
                } else if let Some(status) = msg.strip_prefix("calstatus:") {
                    if let Some((page, _)) = &settings {
                        let _ = page.evaluate_script(&format!("said({})", json!(status)));
                    }
                } else if let Some(on) = msg.strip_prefix("capture:") {
                    let ok = tools::hide_from_capture(hwnd, on == "true");
                    let _ = webview.evaluate_script(&format!("captured({})", ok && on == "true"));
                } else if msg == "clean" {
                    let done = popups.clone();
                    thread::spawn(move || {
                        let _ = done.send_event(format!("data:{}", json!({ "cleaned": tools::clean_memory() })));
                    });
                } else if let Some(on) = msg.strip_prefix("startup:") {
                    startup::set(on == "true");
                    if let Some((page, _)) = &settings {
                        let _ = page.evaluate_script(&format!("startupIs({})", startup::enabled()));
                    }
                } else if msg == "update:check" {
                    let done = popups.clone();
                    thread::spawn(move || {
                        let found = update::latest();
                        let newer = found.as_deref().is_some_and(update::newer);
                        if newer {
                            let _ = done.send_event(format!("data:{}", json!({ "update": found })));
                        }
                        let _ = done.send_event(format!("updstatus:{}", json!({ "latest": found, "newer": newer })));
                    });
                } else if let Some(status) = msg.strip_prefix("updstatus:") {
                    if let Some((page, _)) = &settings {
                        let _ = page.evaluate_script(&format!("updateIs({status})"));
                    }
                } else if let Some(cmd) = msg.strip_prefix("hub:") {
                    if let Some(text) = cmd.strip_prefix("copy:") {
                        hub::copy(text);
                    } else if let Some(text) = cmd.strip_prefix("link:") {
                        hub::qr(&popups, text, "Scan with your phone");
                    } else if cmd == "color" {
                        hub::pick_color(popups.clone());
                    } else if cmd == "pin" {
                        match hub::pin(target, BROWSER_ARGS) {
                            Some(window) => pins.push(window),
                            None => { let _ = popups.send_event(format!("data:{}", json!({ "pinFail": true }))); }
                        }
                    } else if cmd == "browse" {
                        let done = popups.clone();
                        thread::spawn(move || {
                            if let Some(file) = rfd::FileDialog::new().pick_file() {
                                hub::share(&done, file);
                            }
                        });
                    } else if let Some(path) = cmd.strip_prefix("file:").and_then(|i| i.parse().ok()).and_then(shelf::path) {
                        hub::share(&popups, path);
                    }
                } else if let Some((x, y)) = msg.strip_prefix("cursor:").and_then(|p| p.split_once(',')) {
                    let mut r = windows::Win32::Foundation::RECT::default();
                    if unsafe { GetWindowRect(hwnd, &mut r) }.is_ok() {
                        let dx = x.parse::<f64>().unwrap_or(0.0) - (r.left + r.right) as f64 / 2.0;
                        let dy = y.parse::<f64>().unwrap_or(0.0) - r.top as f64 - 28.0 * scale;
                        let _ = webview.evaluate_script(&format!("look({},{})", dx / scale, dy / scale));
                    }
                } else if let Some(query) = msg.strip_prefix("find:q:") {
                    find::search(popups.clone(), query.to_string());
                } else if let Some(i) = msg.strip_prefix("find:open:") {
                    if let Ok(i) = i.parse() {
                        find::open(i);
                    }
                } else if let Some(spec) = msg.strip_prefix("yt:open:") {
                    video = youtube::open(target, popups.clone(), BROWSER_ARGS, spec);
                } else if msg == "yt:close" {
                    video = None;
                } else if msg == "yt:x" {
                    video = None;
                    youtube::closed();
                } else if msg == "rates" {
                    // fetched here because the page itself can't always reach the service
                    let done = popups.clone();
                    thread::spawn(move || {
                        let rates = ureq::get("https://open.er-api.com/v6/latest/USD")
                            .timeout(Duration::from_secs(15))
                            .call()
                            .ok()
                            .and_then(|r| r.into_string().ok())
                            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
                            .map(|j| j["rates"].clone());
                        let state = match rates {
                            Some(r) if r.is_object() => json!({ "rates": r, "ratesError": false }),
                            _ => json!({ "ratesError": true }),
                        };
                        let _ = done.send_event(format!("data:{state}"));
                    });
                } else if msg == "calrefresh" {
                    let feed = popups.clone();
                    thread::spawn(move || send_calendar(&feed));
                } else if let Some(address) = msg.strip_prefix("gcal:") {
                    extras::save_calendar(address);
                    let feed = popups.clone();
                    thread::spawn(move || send_calendar(&feed));
                } else if let Some(index) = msg.strip_prefix("dragout:") {
                    if let Some(path) = index.parse().ok().and_then(shelf::path) {
                        let _ = extras::drag_out(hwnd, &path);
                    }
                } else if let Some(cmd) = msg.strip_prefix("pos:") {
                    let edge = place::set(hwnd, scale, cmd);
                    let _ = webview.evaluate_script(&format!("set_position('{edge}')"));
                } else if msg == "settings:open" {
                    match &settings {
                        Some(_) => {}
                        None => settings = welcome::settings(target, popups.clone(), BROWSER_ARGS),
                    }
                    if let Some((_, w)) = &settings {
                        w.set_minimized(false);
                        w.set_always_on_top(true);
                        w.set_focus();
                        w.set_always_on_top(false);
                    }
                } else if msg == "link:github" {
                    let _ = std::process::Command::new("explorer").arg("https://github.com/abdo1farid/notch").spawn();
                } else if msg == "welcome:check" {
                    if welcome::unread() {
                        let _ = webview.evaluate_script(&format!("welcome({})", json!(welcome::VERSION)));
                    }
                } else if msg == "welcome:read" {
                    popup = welcome::popup(target, popups.clone(), BROWSER_ARGS);
                    if popup.is_some() {
                        welcome::mark_read();
                    }
                } else if msg == "popup:close" {
                    popup = None;
                } else if msg == "update" {
                    let done = updater.clone();
                    thread::spawn(move || {
                        let next = match update::install() {
                            Ok(()) => "quit".to_string(),
                            Err(e) => format!("data:{}", json!({ "updateError": e.to_string() })),
                        };
                        let _ = done.send_event(next);
                    });
                } else if msg == "quit" {
                    *flow = ControlFlow::Exit;
                } else {
                    thread::spawn(move || { let _ = action(&msg); });
                }
            }
            // Alt+F4 sends CloseRequested; ignoring it keeps the notch open.
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } => {
                // Alt+F4 may close the notes, never the notch
                pins.retain(|(_, w)| w.id() != window_id);
                if popup.as_ref().is_some_and(|(_, w)| w.id() == window_id) {
                    popup = None;
                }
                if settings.as_ref().is_some_and(|(_, w)| w.id() == window_id) {
                    settings = None;
                }
            }
            _ => {}
        }
    });
}
