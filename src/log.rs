// A small diary in %APPDATA%\Notch\log.txt, to find out where data stops.
use std::{collections::HashSet, env, fs, io::Write, path::PathBuf, sync::Mutex, time::Instant};

static SEEN: Mutex<Option<(Instant, HashSet<String>)>> = Mutex::new(None);

fn file() -> PathBuf {
    PathBuf::from(env::var_os("APPDATA").unwrap_or_default()).join("Notch").join("log.txt")
}

pub fn start() {
    let _ = fs::create_dir_all(file().parent().unwrap());
    let _ = fs::write(file(), format!("Notch {}\n", env!("CARGO_PKG_VERSION")));
    *SEEN.lock().unwrap() = Some((Instant::now(), HashSet::new()));
    std::panic::set_hook(Box::new(|p| line(&format!("CRASH {p}"))));
}

/// Writes each different line once, with the seconds since start.
pub fn line(text: &str) {
    let Ok(mut seen) = SEEN.lock() else { return };
    let Some((since, lines)) = seen.as_mut() else { return };
    if lines.len() < 200 && lines.insert(text.to_string()) {
        if let Ok(mut f) = fs::OpenOptions::new().append(true).open(file()) {
            let _ = writeln!(f, "{:>6.1}s  {text}", since.elapsed().as_secs_f32());
        }
    }
}

/// Records which kinds of message arrive, never what is in them.
pub fn message(msg: &str) {
    let kind = msg.split(':').next().unwrap_or("");
    if kind == "data" {
        let json = msg.get(5..).unwrap_or("");
        let value: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
        let keys: Vec<&String> = value.as_object().map(|o| o.keys().collect()).unwrap_or_default();
        line(&format!("got data {keys:?}"));
    } else if kind != "tick" {
        line(&format!("got {kind}"));
    }
}
