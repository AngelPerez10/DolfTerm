//! The pixels of a window.

use dolf_platform::PlatformError;

use super::last_error;
use super::post::ensure_owned;

/// A copy of a window's client area: `width` x `height` pixels, BGRA, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Captures the client area of `hwnd` with `PrintWindow` (full content, so flip-model swap
/// chains are included). In physical pixels only after [`init_dpi_awareness`]. Read-only, but
/// checked like the posts so that tests only ever look at the window under test.
///
/// # Errors
/// As [`post_char`]; [`PlatformError::Win32`] if a GDI call or `PrintWindow` fails.
pub fn capture_client(hwnd: isize, owner_pid: u32) -> Result<Capture, PlatformError> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::Storage::Xps::{PW_CLIENTONLY, PrintWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, PW_RENDERFULLCONTENT};

    let hwnd = ensure_owned(hwnd, owner_pid)?;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: valid out pointer; the window was just checked.
    if unsafe { GetClientRect(hwnd, &raw mut rect) } == 0 {
        return Err(last_error("GetClientRect"));
    }
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    let (Ok(width), Ok(height)) = (u32::try_from(w), u32::try_from(h)) else {
        return Err(PlatformError::Win32 {
            call: "GetClientRect",
            code: 0,
        });
    };
    if width == 0 || height == 0 {
        return Ok(Capture {
            width,
            height,
            bgra: Vec::new(),
        });
    }
    let mut bgra = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: standard GDI capture: every object created here is selected out and deleted (or
    // released) below on every path; `bgra` holds exactly `height` rows of `width` 32-bit pixels,
    // which is what the top-down 32 bpp BITMAPINFO asks GetDIBits to write.
    let ok = unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let mem = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bitmap);
        let printed = PrintWindow(hwnd, mem, PW_CLIENTONLY | PW_RENDERFULLCONTENT) != 0;
        SelectObject(mem, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).unwrap_or(40),
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let rows = GetDIBits(
            mem,
            bitmap,
            0,
            height,
            bgra.as_mut_ptr().cast(),
            &raw mut info,
            DIB_RGB_COLORS,
        );
        DeleteObject(bitmap);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
        printed && rows == h
    };
    if !ok {
        return Err(last_error("PrintWindow"));
    }
    Ok(Capture {
        width,
        height,
        bgra,
    })
}
