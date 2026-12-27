use std::{env, error::Error, fs, io::Read};

// Put your GitHub user and repository here. The repository must be public.
const REPO: &str = "abdo1farid/notch";

/// The version of the latest release, if it is newer than this build.
pub fn check() -> Option<String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let body = ureq::get(&url).set("User-Agent", "notch").call().ok()?.into_string().ok()?;
    let json: serde_json::Value = serde_json::from_str(&body).ok()?;
    let latest = json["tag_name"].as_str()?.trim_start_matches('v').to_string();
    let parse = |v: &str| v.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    (parse(&latest) > parse(env!("CARGO_PKG_VERSION"))).then_some(latest)
}

/// Downloads the new notch.exe, swaps it in and starts it.
pub fn install() -> Result<(), Box<dyn Error>> {
    let url = format!("https://github.com/{REPO}/releases/latest/download/notch.exe");
    let mut bytes = Vec::new();
    ureq::get(&url).call()?.into_reader().read_to_end(&mut bytes)?;
    if !bytes.starts_with(b"MZ") {
        return Err("the download is not a program".into());
    }
    let exe = env::current_exe()?;
    let (new, old) = (exe.with_extension("new.exe"), exe.with_extension("old.exe"));
    fs::write(&new, bytes)?;
    let _ = fs::remove_file(&old);
    fs::rename(&exe, &old)?; // Windows lets a running program be renamed
    if let Err(e) = fs::rename(&new, &exe) {
        fs::rename(&old, &exe)?;
        return Err(e.into());
    }
    std::process::Command::new(&exe).spawn()?;
    Ok(())
}
