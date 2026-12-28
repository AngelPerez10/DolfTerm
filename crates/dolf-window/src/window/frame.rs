//! The custom frame: its hit tests, caption buttons and cursors.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, ABM_GETSTATE, ABS_AUTOHIDE,
    APPBARDATA, SHAppBarMessage,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GetCursorPos, HCURSOR, HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTCLIENT, HTLEFT,
    HTNOWHERE, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
    SetCursor, ShowWindow, WM_GETMINMAXINFO, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK,
    WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSELEAVE, WM_NCMOUSEMOVE,
};

use super::geometry::{client_extent, frame_px, is_zoomed, min_max_info};
use super::pointer::lparam_point;
use super::state::State;
use crate::WindowEvent;
use crate::chrome::{self, CaptionButton, ResizeCursor};

/// `WM_MOUSELEAVE` (winuser.h). The `windows` crate exports it only with the
/// `Win32_UI_Controls` feature, which this crate does not enable for one constant.
pub(super) const WM_MOUSELEAVE: u32 = 0x02A3;

/// Which edges of the monitor of `hwnd` hold an auto-hide taskbar, as (left, top, right,
/// bottom). Asks the shell (`SHAppBarMessage`) only when some taskbar auto-hides; all `false`
/// if the monitor cannot be read.
fn autohide_edges(hwnd: HWND) -> (bool, bool, bool, bool) {
    let none = (false, false, false, false);
    let size = u32::try_from(std::mem::size_of::<APPBARDATA>()).unwrap_or(0);
    let mut query = APPBARDATA {
        cbSize: size,
        ..Default::default()
    };
    // SAFETY: a valid, sized APPBARDATA alive for the call.
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &raw mut query) };
    if state & ABS_AUTOHIDE as usize == 0 {
        return none;
    }
    // SAFETY: any window handle; the default makes the call never fail.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: u32::try_from(std::mem::size_of::<MONITORINFO>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: a valid, sized out pointer; an invalid monitor only makes the call fail.
    if !unsafe { GetMonitorInfoW(monitor, &raw mut info) }.as_bool() {
        return none;
    }
    let on = |edge: u32| {
        let mut data = APPBARDATA {
            cbSize: size,
            uEdge: edge,
            rc: info.rcMonitor,
            ..Default::default()
        };
        // SAFETY: as above; the result is the bar's window handle, or 0 if there is none.
        unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &raw mut data) != 0 }
    };
    (on(ABE_LEFT), on(ABE_TOP), on(ABE_RIGHT), on(ABE_BOTTOM))
}

/// `WM_NCCALCSIZE` of a custom frame: takes [`chrome::client_insets`] off the proposed window
/// rectangle, and maximized also [`chrome::autohide_insets`] (so an auto-hide taskbar can still
/// come up). With wParam TRUE lParam points to `NCCALCSIZE_PARAMS`, whose first member is
/// that rectangle; with FALSE it points to the rectangle itself. Either way the first `RECT`
/// becomes the client area.
fn nc_calc_size(state: &State, hwnd: HWND, lparam: LPARAM) -> Option<LRESULT> {
    let rect = lparam.0 as *mut RECT;
    if rect.is_null() {
        return None;
    }
    let frame = frame_px(state.frame_dpi(hwnd));
    let maximized = is_zoomed(hwnd);
    let (mut l, mut t, mut r, mut b) = chrome::client_insets(maximized, frame);
    if maximized {
        let (left, top, right, bottom) = autohide_edges(hwnd);
        let gap = chrome::autohide_insets(left, top, right, bottom);
        (l, t, r, b) = (l + gap.0, t + gap.1, r + gap.2, b + gap.3);
    }
    // SAFETY: WM_NCCALCSIZE always arrives through a synchronous send (the system refuses to
    // post it, see the test `posted_pointer_messages_are_refused`, and marshals it across
    // processes) whose non-null lParam points to a writable RECT (alone or first in
    // NCCALCSIZE_PARAMS), alive for the whole send. Unaligned: nothing guarantees a sender's
    // alignment.
    let mut proposed = unsafe { rect.read_unaligned() };
    proposed.left = proposed.left.saturating_add(l);
    proposed.top = proposed.top.saturating_add(t);
    proposed.right = proposed.right.saturating_sub(r).max(proposed.left);
    proposed.bottom = proposed.bottom.saturating_sub(b).max(proposed.top);
    // SAFETY: as above.
    unsafe { rect.write_unaligned(proposed) };
    Some(LRESULT(0))
}

/// `WM_NCHITTEST` of a custom frame: the app's regions inside the client area; outside it only
/// the resize edges `DefWindowProcW` reports (S16).
fn nc_hit_test(state: &State, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let (x, y) = lparam_point(lparam.0);
    let mut point = POINT { x, y };
    // SAFETY: a window owned by this thread and a valid in/out pointer.
    let mapped = unsafe { ScreenToClient(hwnd, &raw mut point) }.as_bool();
    let client = client_extent(hwnd);
    if mapped && (0..client.0).contains(&point.x) && (0..client.1).contains(&point.y) {
        let frame = frame_px(state.frame_dpi(hwnd));
        let hit = chrome::hit_test(
            (point.x, point.y),
            client,
            &state.regions.borrow(),
            frame,
            is_zoomed(hwnd),
        );
        return LRESULT(isize::try_from(hit).unwrap_or_default());
    }
    // SAFETY: forwarding the original arguments.
    let system = unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    let edge = u32::try_from(system.0).is_ok_and(|code| {
        [
            HTLEFT,
            HTRIGHT,
            HTTOP,
            HTTOPLEFT,
            HTTOPRIGHT,
            HTBOTTOM,
            HTBOTTOMLEFT,
            HTBOTTOMRIGHT,
        ]
        .contains(&code)
    });
    if edge {
        system
    } else {
        LRESULT(isize::try_from(HTNOWHERE).unwrap_or_default())
    }
}

/// The caption button of a non-client mouse message's wParam (its hit-test code).
fn caption_button(wp: usize) -> Option<CaptionButton> {
    u32::try_from(wp).ok().and_then(CaptionButton::from_hit)
}

/// `WM_NCMOUSEMOVE` of a custom frame: reports the hovered button and asks for the
/// `WM_NCMOUSELEAVE` that clears it. `DefWindowProcW` still sees the message (Snap Layouts).
fn nc_mouse_move(state: &State, hwnd: HWND, wp: usize) {
    state.set_hover(caption_button(wp));
    track_nc_leave(state, hwnd);
}

/// Asks for a `WM_NCMOUSELEAVE` (which clears the hover and the press) unless one is pending.
fn track_nc_leave(state: &State, hwnd: HWND) {
    if !state.nc_tracking.get() {
        let mut track = TRACKMOUSEEVENT {
            cbSize: u32::try_from(size_of::<TRACKMOUSEEVENT>()).unwrap_or(u32::MAX),
            dwFlags: TME_LEAVE | TME_NONCLIENT,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        // SAFETY: a window owned by this thread and a fully initialised TRACKMOUSEEVENT. A
        // failure only means the next move asks again.
        let tracking = unsafe { TrackMouseEvent(&raw mut track) }.is_ok();
        state.nc_tracking.set(tracking);
    }
}

/// `WM_NCLBUTTONUP` over a caption button: acts only if this window recorded a press of that
/// same button (S16), then ends the press.
fn nc_button_up(state: &State, hwnd: HWND, button: CaptionButton) {
    let pressed = state.pressed.get();
    if pressed == Some(button) {
        click_caption(state, hwnd, button);
    }
    state.set_pressed(None);
}

/// What a click on a caption button does.
pub(super) fn click_caption(state: &State, hwnd: HWND, button: CaptionButton) {
    match button {
        CaptionButton::Minimize => show(hwnd, SW_MINIMIZE),
        CaptionButton::Maximize => show(
            hwnd,
            if is_zoomed(hwnd) {
                SW_RESTORE
            } else {
                SW_MAXIMIZE
            },
        ),
        // The same path as WM_CLOSE: the app decides.
        CaptionButton::Close => state.push(WindowEvent::CloseRequested),
    }
}

fn show(hwnd: HWND, cmd: windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD) {
    // SAFETY: a window owned by this thread. The return value is the previous visibility, not
    // an error.
    let _ = unsafe { ShowWindow(hwnd, cmd) };
}

/// `WM_SETCURSOR` with a custom frame: the cursor the app's regions ask for (drag cursor,
/// resize zones, then the I-beam of the text area); the arrow when the pointer cannot be mapped.
fn custom_frame_cursor(state: &State, hwnd: HWND, hit: u32) -> chrome::CursorKind {
    let mut point = POINT::default();
    // SAFETY: valid out pointers; a window owned by this thread.
    let mapped = unsafe { GetCursorPos(&raw mut point) }.is_ok()
        // SAFETY: as above.
        && unsafe { ScreenToClient(hwnd, &raw mut point) }.as_bool();
    let regions = state.regions.borrow();
    if mapped {
        chrome::cursor_kind(hit, (point.x, point.y), &regions)
    } else if hit == HTCLIENT {
        // Without a position only the drag cursor can apply.
        regions
            .drag_cursor
            .map_or(chrome::CursorKind::Arrow, chrome::CursorKind::Resize)
    } else {
        chrome::CursorKind::Arrow
    }
}

/// `WM_SETCURSOR` over the client area: sets the cursor the window asks for. `None` leaves the
/// class arrow to `DefWindowProcW`.
pub(super) fn set_cursor(state: &State, hwnd: HWND, hit: u32) -> Option<LRESULT> {
    let cursor = if state.custom_frame {
        match custom_frame_cursor(state, hwnd, hit) {
            chrome::CursorKind::Arrow => return None,
            chrome::CursorKind::IBeam => state.ibeam,
            chrome::CursorKind::Resize(ResizeCursor::WestEast) => state.size_cursors.0,
            chrome::CursorKind::Resize(ResizeCursor::NorthSouth) => state.size_cursors.1,
        }
    } else {
        state.ibeam
    };
    // SAFETY: a shared system cursor loaded once, never freed.
    let _ = unsafe { SetCursor(Some(HCURSOR(cursor as *mut c_void))) };
    Some(LRESULT(1))
}

/// The non-client messages of a custom frame; `None` means "pass to `DefWindowProcW`".
pub(super) fn custom_frame_message(
    state: &State,
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> Option<LRESULT> {
    let wp = wparam.0;
    match msg {
        WM_NCCALCSIZE => nc_calc_size(state, hwnd, lparam),
        WM_NCHITTEST => Some(nc_hit_test(state, hwnd, msg, wparam, lparam)),
        WM_GETMINMAXINFO => min_max_info(state, hwnd, lparam),
        WM_NCMOUSEMOVE => {
            nc_mouse_move(state, hwnd, wp);
            None
        }
        WM_NCMOUSELEAVE => {
            state.nc_tracking.set(false);
            state.set_hover(None);
            // A press the pointer took out of the title bar is over (S16).
            state.set_pressed(None);
            None
        }
        // A double click on a button is its second press; on the caption DefWindowProcW
        // maximizes or restores.
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK => {
            let button = caption_button(wp);
            state.set_pressed(button);
            if button.is_some() {
                // The leave that ends the press even if no move started the tracking.
                track_nc_leave(state, hwnd);
            }
            // DefWindowProcW would draw and track the classic caption buttons.
            button.map(|_| LRESULT(0))
        }
        WM_NCLBUTTONUP => {
            let Some(button) = caption_button(wp) else {
                state.set_pressed(None);
                return None;
            };
            nc_button_up(state, hwnd, button);
            Some(LRESULT(0))
        }
        _ => None,
    }
}
