// Volume, brightness, dark mode and the network name for the Controls tab.
use std::{os::windows::process::CommandExt, process::Command};
use windows::{
    Networking::Connectivity::NetworkInformation,
    Win32::{
        Media::Audio::{eConsole, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator},
        System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED},
    },
};

fn speaker() -> windows::core::Result<IAudioEndpointVolume> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)
    }
}

pub fn volume() -> Option<u32> {
    unsafe { Some((speaker().ok()?.GetMasterVolumeLevelScalar().ok()? * 100.0).round() as u32) }
}

pub fn set_volume(percent: u32) {
    if let Ok(s) = speaker() {
        unsafe {
            let _ = s.SetMasterVolumeLevelScalar(percent.min(100) as f32 / 100.0, std::ptr::null());
        }
    }
}

pub fn network() -> Option<String> {
    Some(NetworkInformation::GetInternetConnectionProfile().ok()?.ProfileName().ok()?.to_string())
}

fn powershell(script: &str) -> String {
    Command::new("powershell")
        .args(["-NoProfile", "-Command", script])
        .creation_flags(0x0800_0000) // no console window
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// None on screens Windows can't dim, such as most desktop monitors.
pub fn brightness() -> Option<u32> {
    powershell("(Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightness).CurrentBrightness")
        .lines()
        .next()?
        .parse()
        .ok()
}

pub fn set_brightness(percent: u32) {
    powershell(&format!(
        "Get-CimInstance -Namespace root/WMI -ClassName WmiMonitorBrightnessMethods | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{{Timeout=1;Brightness=[byte]{}}}",
        percent.min(100)
    ));
}

const THEME: &str = "HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";

pub fn is_dark() -> bool {
    powershell(&format!("(Get-ItemProperty '{THEME}').AppsUseLightTheme")) == "0"
}

pub fn toggle_dark() {
    let light = u8::from(is_dark());
    powershell(&format!(
        "Set-ItemProperty '{THEME}' AppsUseLightTheme {light}; Set-ItemProperty '{THEME}' SystemUsesLightTheme {light}"
    ));
}
