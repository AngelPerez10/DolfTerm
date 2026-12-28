//! Finding a window of a process and reading what it shows.

use std::time::{Duration, Instant};

use dolf_platform::PlatformError;
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GCLP_HICON, GW_OWNER, GetClassLongPtrW, GetDesktopWindow, GetWindow,
    GetWindowTextW, ICON_BIG, IsWindowVisible, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETICON,
};
use windows_sys::core::BOOL;

use super::post::{ERROR_INVALID_PARAMETER, ensure_owned};
use super::{as_hwnd, last_error, window_pid};

/// How often [`find_window_of_process`] looks again.
const POLL: Duration = Duration::from_millis(20);

struct Search {
    pid: u32,
    found: Option<isize>,
}

unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` is the address of the live `Search` passed to EnumWindows below, which
    // is borrowed exclusively for the duration of the enumeration.
    let search = unsafe { &mut *(lparam as *mut Search) };
    let id = hwnd as isize;
    // SAFETY: plain queries on a window handle given by EnumWindows.
    let (visible, owner) = unsafe { (IsWindowVisible(hwnd) != 0, GetWindow(hwnd, GW_OWNER)) };
    if visible && owner.is_null() && window_pid(id) == Some(search.pid) {
        search.found = Some(id);
        return 0;
    }
    1
}

/// The first visible, unowned top-level window of process `pid`, waiting up to `timeout` for it
/// to appear.
#[must_use]
pub fn find_window_of_process(pid: u32, timeout: Duration) -> Option<isize> {
    let deadline = Instant::now() + timeout;
    loop {
        let mut search = Search { pid, found: None };
        // SAFETY: `visit` matches WNDENUMPROC and only dereferences the `Search` passed here,
        // which outlives the call. The result is FALSE when `visit` stops early, so it is not
        // an error indicator here.
        unsafe { EnumWindows(Some(visit), std::ptr::from_mut(&mut search) as LPARAM) };
        if search.found.is_some() {
            return search.found;
        }
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        std::thread::sleep(POLL.min(deadline - now));
    }
}

/// The title bar text of `hwnd` (empty if it is not a window). Read-only, so no owner check.
#[must_use]
pub fn window_text(hwnd: isize) -> String {
    let mut buf = [0u16; 1024];
    // SAFETY: the buffer pointer and its length (in characters) match; an invalid handle only
    // makes the call return 0.
    let n = unsafe { GetWindowTextW(as_hwnd(hwnd), buf.as_mut_ptr(), 1024) };
    let n = usize::try_from(n).unwrap_or(0).min(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// The desktop window (owned by the system, never by a test process); for negative tests.
#[must_use]
pub fn desktop_window() -> isize {
    // SAFETY: plain query.
    unsafe { GetDesktopWindow() as isize }
}

/// The DPI of `hwnd` (96 = 100 %), or 96 if it is not a window. Read-only, so no owner check.
#[must_use]
pub fn window_dpi(hwnd: isize) -> u32 {
    // SAFETY: plain query; an invalid handle makes it return 0.
    match unsafe { GetDpiForWindow(as_hwnd(hwnd)) } {
        0 => 96,
        dpi => dpi,
    }
}

/// The client area size of `hwnd` in physical pixels (after [`init_dpi_awareness`]). Read-only,
/// but checks the owner like the posts do.
///
/// # Errors
/// As [`post_char`]; [`PlatformError::Win32`] if the rectangle cannot be read.
pub fn client_size(hwnd: isize, owner_pid: u32) -> Result<(i32, i32), PlatformError> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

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
    Ok((rect.right - rect.left, rect.bottom - rect.top))
}

/// The screen point of the client point `p` of `hwnd` (physical pixels only after
/// [`init_dpi_awareness`]). Read-only, but checks the owner like the posts do.
///
/// # Errors
/// As [`post_char`]; [`PlatformError::Win32`] if the point cannot be mapped.
pub fn client_to_screen(
    hwnd: isize,
    owner_pid: u32,
    p: (i32, i32),
) -> Result<(i32, i32), PlatformError> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    let mut point = POINT { x: p.0, y: p.1 };
    // SAFETY: valid in/out pointer that outlives the call; the window was just checked.
    if unsafe { ClientToScreen(hwnd, &raw mut point) } == 0 {
        return Err(last_error("ClientToScreen"));
    }
    Ok((point.x, point.y))
}

/// The answer of `hwnd` to `WM_NCHITTEST` at the screen point `p` (an `HT*` code; `p` in
/// physical pixels after [`init_dpi_awareness`]). The message is sent (it changes no state)
/// with a timeout, so a hung app cannot block the test; the owner is checked first.
///
/// # Errors
/// As [`post_char`]; [`PlatformError::Win32`] if the send fails or times out.
pub fn nc_hit_test(hwnd: isize, owner_pid: u32, p: (i32, i32)) -> Result<u32, PlatformError> {
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_NCHITTEST;
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    let (Ok(x), Ok(y)) = (i16::try_from(p.0), i16::try_from(p.1)) else {
        return Err(PlatformError::Win32 {
            call: "nc_hit_test",
            code: ERROR_INVALID_PARAMETER,
        });
    };
    let bits = u32::from(x.cast_unsigned()) | (u32::from(y.cast_unsigned()) << 16);
    let mut result = 0usize;
    // SAFETY: `result` outlives the call; the message carries no pointers.
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_NCHITTEST,
            0,
            isize::try_from(bits.cast_signed()).unwrap_or(0),
            SMTO_ABORTIFHUNG,
            2000,
            &raw mut result,
        )
    };
    if sent == 0 {
        return Err(last_error("SendMessageTimeoutW"));
    }
    Ok(u32::try_from(result).unwrap_or(0))
}

/// Whether `hwnd` has an icon: `WM_GETICON` (big only: the small kind returns a system icon
/// when the app set none) or the class icon. Read-only, but checks the owner like the posts do.
/// The message is sent with a timeout so a hung app cannot block the test.
///
/// # Errors
/// As [`post_char`].
pub fn window_icon(hwnd: isize, owner_pid: u32) -> Result<bool, PlatformError> {
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    let mut icon = 0usize;
    // SAFETY: `icon` outlives the call; the message carries no other pointers.
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            ICON_BIG as usize,
            0,
            SMTO_ABORTIFHUNG,
            2000,
            &raw mut icon,
        )
    };
    if sent != 0 && icon != 0 {
        return Ok(true);
    }
    // SAFETY: plain query on a window handle; an invalid one makes it return 0.
    Ok(unsafe { GetClassLongPtrW(hwnd, GCLP_HICON) } != 0)
}
