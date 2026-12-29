// The shelf only remembers where files are. Removing one here never deletes the file.
use serde_json::{json, Value};
use std::{env, fs, os::windows::process::CommandExt, path::PathBuf, process::Command};

fn store() -> PathBuf {
    PathBuf::from(env::var_os("APPDATA").unwrap_or_default()).join("Notch").join("shelf.json")
}

fn load() -> Vec<PathBuf> {
    fs::read(store()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Handles "add:[paths]", "open:2", "show:2", "copy:2", "del:2", "clear" or "list",
/// then returns the shelf for the page.
pub fn handle(cmd: &str) -> Value {
    let mut files = load();
    let (verb, arg) = cmd.split_once(':').unwrap_or((cmd, ""));
    let index = arg.parse::<usize>().ok().filter(|i| *i < files.len());
    match (verb, index) {
        ("add", _) => {
            for path in serde_json::from_str::<Vec<PathBuf>>(arg).unwrap_or_default() {
                files.retain(|f| f != &path);
                files.insert(0, path);
            }
        }
        ("open", Some(i)) => {
            let _ = Command::new("explorer").arg(&files[i]).spawn();
        }
        ("show", Some(i)) => {
            let _ = Command::new("explorer").raw_arg(format!("/select,\"{}\"", files[i].display())).spawn();
        }
        ("copy", Some(i)) => {
            // The path travels in a variable, so odd file names can't run as commands.
            let _ = Command::new("powershell")
                .args(["-NoProfile", "-Command", "Set-Clipboard -LiteralPath $env:NOTCH_FILE"])
                .env("NOTCH_FILE", &files[i])
                .creation_flags(0x0800_0000) // no console window
                .spawn();
        }
        ("del", Some(i)) => {
            files.remove(i);
        }
        ("clear", _) => files.clear(),
        _ => {}
    }
    if matches!(verb, "add" | "del" | "clear") {
        let _ = fs::create_dir_all(store().parent().unwrap());
        let _ = fs::write(store(), serde_json::to_vec(&files).unwrap_or_default());
    }
    files
        .iter()
        .map(|f| json!({
            "name": f.file_name().unwrap_or(f.as_os_str()).to_string_lossy(),
            "missing": !f.exists()
        }))
        .collect()
}

pub fn path(index: usize) -> Option<PathBuf> {
    load().into_iter().nth(index)
}
