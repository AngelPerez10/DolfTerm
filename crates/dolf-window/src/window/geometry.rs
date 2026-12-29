//! Sizes, DPI and the attributes of the frame.

use windows::Win32::Foundation::COLORREF;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, GetSystemMetricsForDpi,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetWindowRect, IsZoomed, MINMAXINFO, SIZE_MINIMIZED, SM_CXFRAME,
    SM_CXPADDEDBORDER, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos,
};
use windows::core::BOOL;

use super::icon::set_icons;
use super::options::WindowError;
use super::procedure::loword;
use super::state::State;
use super::{EX_STYLE, STYLE};
use crate::WindowEvent;
use crate::chrome;

/// Largest accepted client size per axis, in DIP.
pub(super) const MAX_CLIENT_DIP: u32 = 16_384;

/// DPIs a `WM_DPICHANGED` may set for the frame and the icons (25 % to 2000 %); others come
/// only from a spoof and are ignored there.
const FRAME_DPI: std::ops::RangeInclusive<u32> = 24..=1920;

/// The dark title bar and, for a custom frame, the black caption colour.
pub(super) fn set_dwm_attributes(hwnd: HWND, custom_frame: bool) -> Result<(), WindowError> {
    let dark = windows::core::BOOL(1);
    // SAFETY: the attribute is a BOOL and the pointer/size describe `dark`.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            std::ptr::from_ref(&dark).cast(),
            u32::try_from(size_of::<windows::core::BOOL>()).unwrap_or(4),
        )
    }
    .map_err(|e| WindowError::win32("DwmSetWindowAttribute", &e))?;
    if custom_frame {
        let black = COLORREF(0);
        // SAFETY: the attribute is a COLORREF and the pointer/size describe `black`. Only
        // cosmetic (the frame's caption colour), so a failure is ignored.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                std::ptr::from_ref(&black).cast(),
                u32::try_from(size_of::<COLORREF>()).unwrap_or(4),
            )
        };
    }
    Ok(())
}

/// The DPI of `hwnd` (96 for an invalid handle).
pub(super) fn window_dpi(hwnd: HWND) -> u32 {
    // SAFETY: plain query; returns 0 for an invalid handle.
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => 96,
        dpi => dpi,
    }
}

/// The resize frame thickness of a custom-frame window at `dpi`.
pub(super) fn frame_px(dpi: u32) -> i32 {
    // SAFETY: plain queries.
    let (frame, padding) = unsafe {
        (
            GetSystemMetricsForDpi(SM_CXFRAME, dpi),
            GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi),
        )
    };
    frame.saturating_add(padding).max(0)
}

/// Outer window size for a client area of `client_dip` at `dpi`. A custom frame has no caption:
/// only its frame is added (see [`chrome::client_insets`]).
pub(super) fn outer_size(
    client_dip: (u32, u32),
    dpi: u32,
    custom_frame: bool,
) -> Result<(i32, i32), WindowError> {
    let width = chrome::scale(client_dip.0, dpi);
    let height = chrome::scale(client_dip.1, dpi);
    if custom_frame {
        let (left, top, right, bottom) = chrome::client_insets(false, frame_px(dpi));
        return Ok((
            width.saturating_add(left + right),
            height.saturating_add(top + bottom),
        ));
    }
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    // SAFETY: valid in/out pointer.
    unsafe { AdjustWindowRectExForDpi(&raw mut rect, STYLE, false, EX_STYLE, dpi) }
        .map_err(|e| WindowError::win32("AdjustWindowRectExForDpi", &e))?;
    Ok((rect.right - rect.left, rect.bottom - rect.top))
}

pub(super) fn dpi_changed(state: &State, hwnd: HWND, wp: usize, lparam: LPARAM) {
    let dpi = loword(wp);
    // Pushed before applying the rectangle so the app sees the new DPI before the
    // Resized that SetWindowPos produces.
    state.push(WindowEvent::DpiChanged { dpi });
    if FRAME_DPI.contains(&dpi) {
        // Set before SetWindowPos, whose WM_NCCALCSIZE computes the frame at it.
        state.dpi.set(dpi);
        if let Some(id) = state.icon_resource {
            set_icons(state, hwnd, id, dpi);
        }
    }
    let suggested = lparam.0 as *const RECT;
    if !suggested.is_null() {
        // SAFETY: WM_DPICHANGED always arrives through a synchronous send (the system
        // refuses to post it, see the test `posted_dpi_change_is_refused`) whose
        // non-null lParam points to the suggested RECT, alive for the whole send. From
        // another process Windows copies the RECT, whose values may then be any.
        // Unaligned read: nothing guarantees a sender's alignment.
        let rect = unsafe { suggested.read_unaligned() };
        // SAFETY: a window owned by this thread; no pointers.
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                None,
                rect.left,
                rect.top,
                rect.right.saturating_sub(rect.left),
                rect.bottom.saturating_sub(rect.top),
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
        };
    }
}

/// `WM_MOVE`: queues, once per move by the user, that the window reached a second display, and
/// says whether it did now. Moves by the app or the system change display at once: there is
/// nothing to prepare.
pub(super) fn reached_second_display(state: &State, hwnd: HWND) -> bool {
    if state.modal_depth.get() == 0 || state.second_display.get() {
        return false;
    }
    let mut rect = RECT::default();
    // SAFETY: valid out pointer; an invalid handle only makes the call fail.
    if unsafe { GetWindowRect(hwnd, &raw mut rect) }.is_err() {
        return false;
    }
    // The window rectangle includes the invisible resize borders: a window that only touches
    // the edge of its display is not on the next one.
    let border = 2 * frame_px(state.dpi.get());
    rect.left += border;
    rect.right -= border;
    if displays_under(&rect) < 2 {
        return false;
    }
    state.second_display.set(true);
    state.push(WindowEvent::SecondDisplay);
    true
}

/// How many displays `rect` covers a part of.
fn displays_under(rect: &RECT) -> usize {
    unsafe extern "system" fn count(_: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `&mut usize` below, alive and unshared for the whole call.
        unsafe { *(data.0 as *mut usize) += 1 };
        true.into()
    }
    let mut displays = 0_usize;
    let data = LPARAM(&raw mut displays as isize);
    // SAFETY: a valid rectangle, and a callback that runs only during this call and does not
    // unwind (it adds at most one per display).
    let _ = unsafe { EnumDisplayMonitors(None, Some(rect), Some(count), data) };
    displays
}

/// The display that holds most of the window.
pub(super) fn display_of(hwnd: HWND) -> isize {
    // SAFETY: plain query on a window handle.
    unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) }.0 as isize
}

pub(super) fn is_zoomed(hwnd: HWND) -> bool {
    // SAFETY: plain query on a window of this thread.
    unsafe { IsZoomed(hwnd) }.as_bool()
}

/// The client-area size of `hwnd` (0 x 0 if it cannot be read).
pub(super) fn client_extent(hwnd: HWND) -> (i32, i32) {
    let mut rect = RECT::default();
    // SAFETY: valid out pointer; an invalid handle only makes the call fail.
    if unsafe { GetClientRect(hwnd, &raw mut rect) }.is_err() {
        return (0, 0);
    }
    (rect.right - rect.left, rect.bottom - rect.top)
}

/// `WM_GETMINMAXINFO` of a custom frame: the smallest window keeps a client area of
/// [`chrome::MIN_CLIENT_DIP`].
pub(super) fn min_max_info(state: &State, hwnd: HWND, lparam: LPARAM) -> Option<LRESULT> {
    let info = lparam.0 as *mut MINMAXINFO;
    if info.is_null() {
        return None;
    }
    let dpi = state.frame_dpi(hwnd);
    let (w, h) = chrome::min_track_size(dpi, frame_px(dpi));
    // SAFETY: WM_GETMINMAXINFO always arrives through a synchronous send (the system refuses
    // to post it, see the test `posted_pointer_messages_are_refused`, and marshals it across
    // processes) whose non-null lParam points to a writable MINMAXINFO, alive for the whole
    // send. Unaligned: nothing guarantees a sender's alignment.
    let mut value = unsafe { info.read_unaligned() };
    value.ptMinTrackSize = POINT { x: w, y: h };
    // SAFETY: as above.
    unsafe { info.write_unaligned(value) };
    Some(LRESULT(0))
}

/// The maximized state after a `WM_SIZE` (custom frame): queues `Maximized` when it changes.
/// It comes from the window (`IsZoomed`), not from the message's wParam, which any sender
/// chooses. A minimize keeps the state (restoring it returns to the same one).
pub(super) fn track_maximized(state: &State, hwnd: HWND, wp: usize) {
    if wp == SIZE_MINIMIZED as usize {
        return;
    }
    let maximized = is_zoomed(hwnd);
    if state.maximized.replace(maximized) != maximized {
        state.push(WindowEvent::Maximized(maximized));
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CMONITORS, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    use super::displays_under;

    fn at(left: i32, top: i32, width: i32, height: i32) -> RECT {
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    #[test]
    fn displays_are_counted_by_what_the_rectangle_covers() {
        // SAFETY: plain queries.
        let metric = |index| unsafe { GetSystemMetrics(index) };
        let (x, y) = (metric(SM_XVIRTUALSCREEN), metric(SM_YVIRTUALSCREEN));
        let (w, h) = (metric(SM_CXVIRTUALSCREEN), metric(SM_CYVIRTUALSCREEN));
        let all = usize::try_from(metric(SM_CMONITORS)).unwrap();
        // Larger than every display on each side: no corner is on any of them.
        assert_eq!(displays_under(&at(x - 50, y - 50, w + 100, h + 100)), all);
        // The primary display starts at the origin.
        assert_eq!(displays_under(&at(0, 0, 100, 100)), 1);
        assert_eq!(displays_under(&at(x - 500, y - 500, 100, 100)), 0);
    }
}
