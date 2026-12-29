// Google Calendar, the graphics card, and dragging shelf files out.
use std::{env, fs, os::windows::process::CommandExt, path::{Path, PathBuf}, process::Command};
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::HWND,
        System::{Com::{IBindCtx, IDataObject}, Ole::{IDropSource, DROPEFFECT_COPY}},
        UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop},
    },
};

fn calendar_file() -> PathBuf {
    PathBuf::from(env::var_os("APPDATA").unwrap_or_default()).join("Notch").join("gcal.txt")
}

pub fn save_calendar(address: &str) {
    let file = calendar_file();
    let _ = fs::create_dir_all(file.parent().unwrap());
    let _ = fs::write(file, address.trim());
}

/// The calendar as iCal text. None until an address has been saved.
pub fn calendar() -> Option<Result<String, String>> {
    let address = fs::read_to_string(calendar_file()).ok()?;
    if address.is_empty() {
        return None;
    }
    if !address.starts_with("https://calendar.google.com/") {
        return Some(Err("That is not a Google Calendar address.".into()));
    }
    Some(ureq::get(&address)
        .timeout(std::time::Duration::from_secs(20))
        .call()
        .map_err(|_| "Google did not accept the address.".to_string())
        .and_then(|r| r.into_string().map_err(|e| e.to_string())))
}

/// (usage %, temperature °C). Only NVIDIA cards, which ship with this tool.
pub fn gpu() -> Option<(u32, u32)> {
    let out = Command::new("nvidia-smi")
        .args(["--query-gpu=utilization.gpu,temperature.gpu", "--format=csv,noheader,nounits"])
        .creation_flags(0x0800_0000) // no console window
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let (load, heat) = text.lines().next()?.split_once(',')?;
    Some((load.trim().parse().ok()?, heat.trim().parse().ok()?))
}

/// Hands the file to Windows' own drag and drop. Must run on the window's thread.
pub fn drag_out(hwnd: HWND, path: &Path) -> windows::core::Result<()> {
    unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path.as_os_str()), None::<&IBindCtx>)?;
        let data: IDataObject = item.BindToHandler(None::<&IBindCtx>, &BHID_DataObject)?;
        SHDoDragDrop(hwnd, &data, None::<&IDropSource>, DROPEFFECT_COPY)?;
    }
    Ok(())
}
