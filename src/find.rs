// Search installed apps and the files in your own folders.
use serde_json::json;
use std::{env, fs, os::windows::process::CommandExt, path::Path, process::Command, sync::Mutex, thread, time::{Duration, Instant}};
use tao::event_loop::EventLoopProxy;

type Entry = (String, String, bool); // name, app id or path, is an app
static INDEX: Mutex<Option<(Instant, Vec<Entry>)>> = Mutex::new(None);
static LAST: Mutex<Vec<Entry>> = Mutex::new(Vec::new());

fn walk(dir: &Path, depth: u8, out: &mut Vec<Entry>) {
    let Ok(items) = fs::read_dir(dir) else { return };
    for item in items.flatten() {
        if out.len() >= 30_000 { return; }
        let name = item.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "node_modules" || name == "target" || name == "desktop.ini" { continue; }
        let path = item.path();
        if item.file_type().is_ok_and(|t| t.is_dir()) && depth > 0 { walk(&path, depth - 1, out); }
        out.push((name, path.display().to_string(), false));
    }
}

fn build() -> Vec<Entry> {
    let mut all: Vec<Entry> = Command::new("powershell")
        .args(["-NoProfile", "-Command", "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-StartApps | ForEach-Object { $_.Name + \"`t\" + $_.AppID }"])
        .creation_flags(0x0800_0000)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines()
            .filter_map(|l| l.split_once('\t').map(|(n, id)| (n.to_string(), id.to_string(), true)))
            .collect())
        .unwrap_or_default();
    for root in ["USERPROFILE", "OneDrive"] {
        let Some(base) = env::var_os(root) else { continue };
        for folder in ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"] {
            walk(&Path::new(&base).join(folder), 4, &mut all);
        }
    }
    all
}

pub fn search(proxy: EventLoopProxy<String>, query: String) {
    thread::spawn(move || {
        // the lock also stops two searches building the list at once
        let Ok(mut index) = INDEX.lock() else { return };
        if index.as_ref().is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(300)) {
            *index = Some((Instant::now(), build()));
        }
        let wanted = query.to_lowercase();
        let mut hits: Vec<Entry> = index.as_ref().map(|(_, all)| all.iter().filter(|e| e.0.to_lowercase().contains(&wanted)).cloned().collect()).unwrap_or_default();
        // apps first, then names that start with what was typed, then shorter names
        hits.sort_by_key(|e| (!e.2, !e.0.to_lowercase().starts_with(&wanted), e.0.len()));
        hits.truncate(20);
        let shown: Vec<_> = hits.iter().map(|e| json!({ "name": e.0, "app": e.2, "where": if e.2 { "" } else { &e.1 } })).collect();
        if let Ok(mut last) = LAST.lock() { *last = hits; }
        let _ = proxy.send_event(format!("data:{}", json!({ "found": { "q": query, "items": shown } })));
    });
}

pub fn open(index: usize) {
    let Some((_, target, app)) = LAST.lock().ok().and_then(|l| l.get(index).cloned()) else { return };
    let target = if app { format!("shell:AppsFolder\\{target}") } else { target };
    let _ = Command::new("explorer").arg(target).spawn();
}
