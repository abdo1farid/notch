// Hiding from screen sharing, and trimming memory.
use windows::Win32::{
    Foundation::{CloseHandle, HWND},
    System::{
        ProcessStatus::{K32EmptyWorkingSet, K32EnumProcesses},
        Threading::{OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SET_QUOTA},
    },
    UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE},
};

/// Hidden means you still see the notch, but screen sharing and recordings don't.
pub fn hide_from_capture(hwnd: HWND, hide: bool) -> bool {
    unsafe { SetWindowDisplayAffinity(hwnd, if hide { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }).is_ok() }
}

/// Asks every program we may touch to give back idle memory. Returns the MB freed.
pub fn clean_memory() -> u64 {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    let before = sys.used_memory();
    unsafe {
        let mut ids = [0u32; 2048];
        let mut bytes = 0u32;
        if K32EnumProcesses(ids.as_mut_ptr(), std::mem::size_of_val(&ids) as u32, &mut bytes).as_bool() {
            for id in &ids[..bytes as usize / 4] {
                if let Ok(process) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA, false, *id) {
                    let _ = K32EmptyWorkingSet(process);
                    let _ = CloseHandle(process);
                }
            }
        }
    }
    std::thread::sleep(std::time::Duration::from_secs(1));
    sys.refresh_memory();
    before.saturating_sub(sys.used_memory()) / 1_048_576
}
