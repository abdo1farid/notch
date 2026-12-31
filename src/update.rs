use std::{env, error::Error, fs, io::Read, time::Duration};

// Put your GitHub user and repository here. The repository must be public.
const REPO: &str = "abdo1farid/notch";

/// The version of the latest release, if it is newer than this build.
pub fn check() -> Option<String> {
    let latest = latest()?;
    newer(&latest).then_some(latest)
}

pub fn newer(latest: &str) -> bool {
    let parse = |v: &str| v.split('.').map(|n| n.parse().unwrap_or(0)).collect::<Vec<u32>>();
    parse(latest) > parse(env!("CARGO_PKG_VERSION"))
}

/// The version of the latest release. None if GitHub can't be reached.
pub fn latest() -> Option<String> {
    // GitHub redirects this address to .../releases/tag/vX.Y.Z
    let url = format!("https://github.com/{REPO}/releases/latest");
    let reply = ureq::head(&url).timeout(Duration::from_secs(20)).call().ok()?;
    let latest = reply.get_url().split_once("/releases/tag/")?.1.trim_start_matches('v').to_string();
    Some(latest)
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
