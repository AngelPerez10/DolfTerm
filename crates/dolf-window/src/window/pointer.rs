//! Mouse messages: buttons, moves, the wheel and the capture.

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetCapture, GetDoubleClickTime, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, GetMessageTime, GetSystemMetrics, HTCLIENT, KillTimer,
    SM_CXDOUBLECLK, SM_CYDOUBLECLK, SPI_GETWHEELSCROLLLINES, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SetTimer, SystemParametersInfoW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_RBUTTONDOWN, WM_RBUTTONUP,
};

use super::geometry::{client_extent, frame_px, is_zoomed};
use super::keyboard::key_down;
use super::state::{MoveEvent, Pointer, State};
use crate::chrome::{self};
use crate::events::low_word;
use crate::mouse::{ClickRules, DRAG_TIMER_MS, DragTimer, TimerChange, WheelLines};
use crate::{KeyMods, MouseButton, MouseButtons, WindowEvent};

/// Timer that repeats the last pointer move while a drag holds the pointer outside the client
/// area (and only then).
pub(super) const DRAG_TIMER_ID: usize = 2;

/// `MK_*` flags in the low word of a mouse message's wParam (winuser.h).
const MK_SHIFT: u16 = 0x0004;

const MK_CONTROL: u16 = 0x0008;

/// Asks for the `WM_MOUSELEAVE` that reports the pointer leaving the client area, unless one
/// is pending. Only while the real pointer is in the client area and, with a custom frame, over
/// a part of it that hit-tests as `HTCLIENT`: for a move posted while the pointer is elsewhere
/// (or over the title bar's free space, which is `HTCAPTION`), the system would report a leave
/// at once.
fn track_client_leave(state: &State, hwnd: HWND) {
    if state.client_tracking.get() {
        return;
    }
    let mut point = POINT::default();
    // SAFETY: valid out pointers; a window owned by this thread.
    let inside = unsafe { GetCursorPos(&raw mut point) }.is_ok()
        // SAFETY: as above.
        && unsafe { ScreenToClient(hwnd, &raw mut point) }.as_bool()
        && client_contains(hwnd, point.x, point.y);
    if !inside {
        return;
    }
    if state.custom_frame {
        let hit = chrome::hit_test(
            (point.x, point.y),
            client_extent(hwnd),
            &state.regions.borrow(),
            frame_px(state.frame_dpi(hwnd)),
            is_zoomed(hwnd),
        );
        if hit != HTCLIENT {
            return;
        }
    }
    let mut track = TRACKMOUSEEVENT {
        cbSize: u32::try_from(size_of::<TRACKMOUSEEVENT>()).unwrap_or(u32::MAX),
        dwFlags: TME_LEAVE,
        hwndTrack: hwnd,
        dwHoverTime: 0,
    };
    // SAFETY: a window owned by this thread and a fully initialised TRACKMOUSEEVENT. A
    // failure only means the next move asks again.
    let tracking = unsafe { TrackMouseEvent(&raw mut track) }.is_ok();
    state.client_tracking.set(tracking);
}

/// `WM_MOUSELEAVE`: the pointer left the client area.
pub(super) fn mouse_leave(state: &State) {
    state.client_tracking.set(false);
    // A move back to the same point after the leave is a new one.
    state.last_move.set(None);
    state.push(WindowEvent::MouseLeave);
}

/// How far one wheel notch scrolls, read from `SPI_GETWHEELSCROLLLINES` on every call (the user
/// can change it at any time). `WHEEL_PAGESCROLL` gives [`WheelLines::Page`]; a failure gives
/// three lines, the Windows default.
#[must_use]
pub fn wheel_scroll_lines() -> WheelLines {
    let mut lines = 0u32;
    // SAFETY: SPI_GETWHEELSCROLLLINES writes one UINT through the pointer, which points to
    // `lines` and is valid for the whole call.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETWHEELSCROLLLINES,
            0,
            Some((&raw mut lines).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    WheelLines::from_setting(read.is_ok().then_some(lines))
}

/// The signed point in a mouse message's lParam (`GET_X_LPARAM`, `GET_Y_LPARAM`): negative
/// while the capture holds the pointer left of or above the client area.
pub(super) fn lparam_point(lparam: isize) -> (i32, i32) {
    // Reinterpret the bits; the point is in the low 32.
    #[allow(clippy::cast_sign_loss)]
    let bits = lparam as usize;
    (
        i32::from(low_word(bits).cast_signed()),
        i32::from(low_word(bits >> 16).cast_signed()),
    )
}

/// Modifiers of a mouse message: Shift and Ctrl from its `MK_*` flags, Alt from the key state
/// (mouse messages carry no Alt flag). `AltGr` is never reported for the mouse.
fn mouse_mods(wp: usize) -> KeyMods {
    let flags = low_word(wp);
    KeyMods {
        shift: flags & MK_SHIFT != 0,
        ctrl: flags & MK_CONTROL != 0,
        alt: key_down(VK_MENU.0),
        alt_gr: false,
    }
}

/// The button of a button message and whether it went down.
pub(super) fn button_message(msg: u32) -> Option<(MouseButton, bool)> {
    Some(match msg {
        WM_LBUTTONDOWN => (MouseButton::Left, true),
        WM_LBUTTONUP => (MouseButton::Left, false),
        WM_MBUTTONDOWN => (MouseButton::Middle, true),
        WM_MBUTTONUP => (MouseButton::Middle, false),
        WM_RBUTTONDOWN => (MouseButton::Right, true),
        WM_RBUTTONUP => (MouseButton::Right, false),
        _ => return None,
    })
}

/// The current system double-click rules (read per press: the user can change them).
fn click_rules() -> ClickRules {
    // SAFETY: plain queries.
    let (time_ms, dx, dy) = unsafe {
        (
            GetDoubleClickTime(),
            GetSystemMetrics(SM_CXDOUBLECLK),
            GetSystemMetrics(SM_CYDOUBLECLK),
        )
    };
    ClickRules { time_ms, dx, dy }
}

fn has_capture(hwnd: HWND) -> bool {
    // SAFETY: plain query of this thread's capture.
    let capture = unsafe { GetCapture() };
    capture == hwnd
}

fn release_capture(hwnd: HWND) {
    if has_capture(hwnd) {
        // SAFETY: releases this thread's capture, which `hwnd` holds. It sends
        // WM_CAPTURECHANGED, which finds no button held by then. A failure leaves the capture
        // until the next click or focus change.
        let _ = unsafe { ReleaseCapture() };
    }
}

fn client_contains(hwnd: HWND, x: i32, y: i32) -> bool {
    let mut rect = RECT::default();
    // SAFETY: valid out pointer; a failure counts as inside, so no timer is started.
    if unsafe { GetClientRect(hwnd, &raw mut rect) }.is_err() {
        return true;
    }
    (rect.left..rect.right).contains(&x) && (rect.top..rect.bottom).contains(&y)
}

/// Starts or stops the drag timer so that it runs exactly while a held button keeps the capture
/// with the pointer outside the client area.
fn update_drag_timer(state: &State, hwnd: HWND, captured: bool, inside: bool) {
    let mut drag = state.drag.get();
    let change = drag.update(captured, inside);
    state.drag.set(drag);
    match change {
        TimerChange::Start => {
            // SAFETY: a window owned by this thread; no callback (WM_TIMER is posted).
            if unsafe { SetTimer(Some(hwnd), DRAG_TIMER_ID, DRAG_TIMER_MS, None) } == 0 {
                // No timer: only the repeated moves (auto-scroll) are lost.
                state.drag.set(DragTimer::default());
            }
        }
        TimerChange::Stop => {
            // SAFETY: a window owned by this thread; the timer may already be gone.
            let _ = unsafe { KillTimer(Some(hwnd), DRAG_TIMER_ID) };
        }
        TimerChange::Keep => {}
    }
}

/// Re-evaluates the drag timer for the pointer at (`x`, `y`).
fn track_pointer(state: &State, hwnd: HWND, x: i32, y: i32) {
    let captured = state.buttons.get().any() && has_capture(hwnd);
    let inside = client_contains(hwnd, x, y);
    update_drag_timer(state, hwnd, captured, inside);
}

pub(super) fn mouse_button(
    state: &State,
    hwnd: HWND,
    button: MouseButton,
    down: bool,
    wp: usize,
    lp: isize,
) {
    let (x, y) = lparam_point(lp);
    let mods = mouse_mods(wp);
    state.pointer.set(Pointer { x, y, mods });
    let mut held = state.buttons.get();
    if down {
        if !held.any() {
            // Taken before the button is recorded, so a WM_CAPTURECHANGED that SetCapture sends
            // finds nothing to cancel. The result is the previous capture window.
            // SAFETY: a window owned by this thread.
            let _ = unsafe { SetCapture(hwnd) };
        }
        held.set(button, true);
        state.buttons.set(held);
        let mut counter = state.clicks.get();
        // SAFETY: plain query of the current message's time.
        let now_ms = unsafe { GetMessageTime() }.cast_unsigned();
        let clicks = counter.on_down(button, x, y, now_ms, click_rules());
        state.clicks.set(counter);
        state.push(WindowEvent::MouseDown {
            button,
            x,
            y,
            mods,
            clicks,
        });
    } else {
        if !held.get(button) {
            // Pressed elsewhere, or the press was cancelled: no release to report.
            return;
        }
        held.set(button, false);
        state.buttons.set(held);
        state.push(WindowEvent::MouseUp { button, x, y, mods });
        if !held.any() {
            release_capture(hwnd);
        }
    }
    track_pointer(state, hwnd, x, y);
}

pub(super) fn mouse_move(state: &State, hwnd: HWND, wp: usize, lp: isize) {
    let (x, y) = lparam_point(lp);
    let mods = mouse_mods(wp);
    state.pointer.set(Pointer { x, y, mods });
    track_pointer(state, hwnd, x, y);
    track_client_leave(state, hwnd);
    let event = MoveEvent {
        x,
        y,
        mods,
        buttons: state.buttons.get(),
    };
    // The system re-sends unchanged moves (e.g. when windows change above a still pointer).
    if state.last_move.get() != Some(event) {
        state.last_move.set(Some(event));
        state.push(event.event());
    }
}

/// A drag timer tick: repeats the last pointer move so the app can auto-scroll.
pub(super) fn drag_tick(state: &State) {
    let buttons = state.buttons.get();
    if !state.drag.get().running() || !buttons.any() {
        return; // a stale or spoofed WM_TIMER
    }
    let Pointer { x, y, mods } = state.pointer.get();
    let event = MoveEvent {
        x,
        y,
        mods,
        buttons,
    };
    state.last_move.set(Some(event));
    state.push(event.event());
}

pub(super) fn mouse_wheel(state: &State, hwnd: HWND, wp: usize, lp: isize) {
    let (x, y) = lparam_point(lp);
    let mut point = POINT { x, y };
    // SAFETY: a window owned by this thread and a valid in/out pointer.
    if !unsafe { ScreenToClient(hwnd, &raw mut point) }.as_bool() {
        return;
    }
    state.push(WindowEvent::Wheel {
        x: point.x,
        y: point.y,
        mods: mouse_mods(wp),
        delta: low_word(wp >> 16).cast_signed(),
    });
}

/// The capture or the focus was lost with buttons held: forget them, report the cancel, stop
/// the drag timer and give the capture back if this window still holds it (a spoof).
pub(super) fn cancel_press(state: &State, hwnd: HWND) {
    if !state.buttons.get().any() {
        return;
    }
    state.buttons.set(MouseButtons::default());
    state.push(WindowEvent::MouseCancel);
    update_drag_timer(state, hwnd, false, true);
    release_capture(hwnd);
}
