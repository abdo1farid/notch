// "Start with Windows", stored where Windows keeps each user's startup programs.
use std::{os::windows::process::CommandExt, process::Command};

const KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

fn reg(args: &[&str]) -> bool {
    Command::new("reg")
        .args(args)
        .creation_flags(0x0800_0000) // no console window
        .output()
        .is_ok_and(|o| o.status.success())
}

pub fn enabled() -> bool {
    reg(&["query", KEY, "/v", "Notch"])
}

pub fn set(on: bool) {
    if !on {
        reg(&["delete", KEY, "/v", "Notch", "/f"]);
    } else if let Ok(exe) = std::env::current_exe() {
        let command = format!("\"{}\"", exe.display());
        reg(&["add", KEY, "/v", "Notch", "/t", "REG_SZ", "/d", &command, "/f"]);
    }
}
