// The icon the Start menu shows for an app, as 64x64 BGRA pixels.
use windows::{
    core::HSTRING,
    Win32::{
        Foundation::{HWND, SIZE},
        Graphics::Gdi::{DeleteObject, GetDC, GetDIBits, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS},
        System::Com::{CoInitializeEx, IBindCtx, COINIT_MULTITHREADED},
        UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY},
    },
};

pub fn pixels(aumid: &str) -> Option<Vec<u8>> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let path = HSTRING::from(format!("shell:AppsFolder\\{aumid}"));
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&path, None::<&IBindCtx>).ok()?;
        let bitmap = item.GetImage(SIZE { cx: 64, cy: 64 }, SIIGBF_ICONONLY).ok()?;
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: 64,
                biHeight: -64, // top row first
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut data = vec![0u8; 64 * 64 * 4];
        let screen = GetDC(HWND::default());
        let lines = GetDIBits(screen, bitmap, 0, 64, Some(data.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        ReleaseDC(HWND::default(), screen);
        let _ = DeleteObject(bitmap);
        (lines == 64).then_some(data)
    }
}
