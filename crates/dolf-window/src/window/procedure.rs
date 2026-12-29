//! The window procedure.

use std::ptr;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::UI::WindowsAndMessaging::{
    DefWindowProcW, GWLP_USERDATA, GetWindowLongPtrW, HTCLIENT, InSendMessage, KillTimer,
    SIZE_MINIMIZED, SetTimer, SetWindowLongPtrW, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE,
    WM_DPICHANGED, WM_ENTERMENULOOP, WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITMENULOOP,
    WM_EXITSIZEMOVE, WM_GETOBJECT, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
    WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVE, WM_NCCREATE, WM_NCDESTROY,
    WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS, WM_SIZE, WM_SYSCHAR,
    WM_SYSKEYDOWN, WM_SYSKEYUP, WM_TIMER,
};

use super::CREATING;
use super::frame::{WM_MOUSELEAVE, custom_frame_message, set_cursor};
use super::geometry::{display_of, dpi_changed, reached_second_display, track_maximized};
use super::keyboard::key_message;
use super::pointer::{
    DRAG_TIMER_ID, button_message, cancel_press, drag_tick, mouse_button, mouse_leave, mouse_move,
    mouse_wheel,
};
use super::state::State;
use crate::WindowEvent;
use crate::access::{WM_ACCESS, asks_provider};
use crate::events::low_word;
use crate::run::FrameWait;
use crate::waker::WM_WAKE;

/// Timer that paces the app while a modal size/move or menu loop runs (and only then).
const MODAL_TIMER_ID: usize = 1;
const MODAL_TIMER_MS: u32 = 16;

pub(super) fn loword(v: usize) -> u32 {
    u32::from(low_word(v))
}

fn hiword(v: usize) -> u32 {
    u32::from(low_word(v >> 16))
}

/// A modal loop starts or ends; the app is told only about the end of a move or resize.
fn modal_loop(state: &State, hwnd: HWND, msg: u32) {
    if matches!(msg, WM_ENTERSIZEMOVE | WM_ENTERMENULOOP) {
        state.second_display.set(false);
        state.move_start.set(display_of(hwnd));
        enter_modal(state, hwnd);
    } else {
        exit_modal(state, hwnd);
    }
    if msg == WM_EXITSIZEMOVE {
        state.push(WindowEvent::MoveEnded {
            crossed: display_of(hwnd) != state.move_start.get(),
        });
    }
}

fn enter_modal(state: &State, hwnd: HWND) {
    let depth = state.modal_depth.get();
    state.modal_depth.set(depth.saturating_add(1));
    if depth == 0 {
        // SAFETY: a window owned by this thread; no callback (WM_TIMER is posted).
        let _ = unsafe { SetTimer(Some(hwnd), MODAL_TIMER_ID, MODAL_TIMER_MS, None) };
    }
}

fn exit_modal(state: &State, hwnd: HWND) {
    let depth = state.modal_depth.get().saturating_sub(1);
    state.modal_depth.set(depth);
    if depth == 0 {
        // SAFETY: a window owned by this thread; the timer may already be gone.
        let _ = unsafe { KillTimer(Some(hwnd), MODAL_TIMER_ID) };
    }
}

/// A UI Automation client asks for the provider of the window. The first time, the app describes
/// its interface before the answer, so the client never sees an empty window.
fn get_object(state: &State, hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if !asks_provider(lparam) || state.destroyed() {
        return None;
    }
    if state.access.start(hwnd) {
        state.push(WindowEvent::AccessStarted);
        state.drive(FrameWait::None);
    }
    state.access.answer(hwnd, wparam, lparam)
}

/// Queues what the UI Automation clients asked for, in order.
fn access_requests(state: &State) {
    for request in state.access.requests() {
        state.push(WindowEvent::Access(request));
    }
    state.drive_modal(FrameWait::None);
}

fn sized(state: &State, hwnd: HWND, wp: usize, lparam: LPARAM) {
    if state.custom_frame {
        track_maximized(state, hwnd, wp);
    }
    if wp == SIZE_MINIMIZED as usize {
        state.push(WindowEvent::Minimized);
    } else {
        // lParam carries the client size in its low and high words.
        #[allow(clippy::cast_sign_loss)]
        let size = lparam.0 as usize;
        state.push(WindowEvent::Resized {
            width_px: loword(size),
            height_px: hiword(size),
        });
    }
    state.drive_modal(FrameWait::Bounded);
}

/// Handles a message for `state`; `None` means "pass to `DefWindowProcW`".
fn handle(state: &State, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let wp = wparam.0;
    match msg {
        WM_WAKE => {
            state.wake.clear_pending();
            state.push(WindowEvent::Wake);
            state.drive_modal(FrameWait::None);
        }
        WM_GETOBJECT => return get_object(state, hwnd, wparam, lparam),
        WM_ACCESS => access_requests(state),
        m if m == state.marker => {
            // The marker's payload is the low 32 bits of wParam.
            #[allow(clippy::cast_possible_truncation)]
            state.push(WindowEvent::Marker(wp as u32));
        }
        m if Some(m) == state.test_command => {
            // The command's payload is the low 32 bits of wParam.
            #[allow(clippy::cast_possible_truncation)]
            state.push(WindowEvent::TestCommand(wp as u32));
        }
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
            return key_message(state, hwnd, msg, low_word(wp), lparam.0);
        }
        // No system composition window: the app draws the provisional text itself.
        WM_IME_STARTCOMPOSITION => {}
        WM_IME_COMPOSITION | WM_IME_ENDCOMPOSITION if state.ime_cancelling.get() => {}
        WM_IME_COMPOSITION => {
            // lParam carries only the GCS_* flags (low 32 bits); the strings are read from the
            // window's own input context. Not passed to DefWindowProcW, so the confirmed text
            // does not come back as WM_IME_CHAR/WM_CHAR.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let flags = lparam.0 as u32;
            for event in crate::ime::composition_events(hwnd, flags) {
                state.push(event);
            }
        }
        WM_IME_ENDCOMPOSITION => state.push(WindowEvent::ImeEnd),
        WM_CHAR | WM_SYSCHAR => {
            let unit = low_word(wp);
            if msg == WM_SYSCHAR && unit == u16::from(b' ') {
                // Alt+Space: DefWindowProcW opens the system menu.
                return None;
            }
            if let Some(c) = state.utf16.borrow_mut().push(unit) {
                state.push(WindowEvent::Text(c));
            }
        }
        WM_SETFOCUS => state.push(WindowEvent::Focus(true)),
        WM_KILLFOCUS => {
            cancel_press(state, hwnd);
            // A caption press ends too (S16); nothing is ever pressed without a custom frame.
            state.set_pressed(None);
            state.push(WindowEvent::Focus(false));
        }
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_RBUTTONDOWN
        | WM_RBUTTONUP => {
            if let Some((button, down)) = button_message(msg) {
                mouse_button(state, hwnd, button, down, wp, lparam.0);
            }
        }
        WM_MOUSEMOVE => mouse_move(state, hwnd, wp, lparam.0),
        WM_MOUSELEAVE => mouse_leave(state),
        WM_MOUSEWHEEL => mouse_wheel(state, hwnd, wp, lparam.0),
        WM_CAPTURECHANGED => {
            cancel_press(state, hwnd);
            state.set_pressed(None);
        }
        WM_SETCURSOR => {
            // The hit-test code is the low word of lParam; wParam is the window under the
            // pointer (this one: it has no children).
            #[allow(clippy::cast_sign_loss)]
            let hit = u32::from(low_word(lparam.0 as usize));
            if hit != HTCLIENT || wp != hwnd.0 as usize {
                return None;
            }
            return set_cursor(state, hwnd, hit);
        }
        WM_SIZE => sized(state, hwnd, wp, lparam),
        WM_MOVE => {
            if reached_second_display(state, hwnd) {
                // At once: the sooner the app knows, the more it has ready by the crossing.
                state.drive_modal(FrameWait::None);
            }
            return None;
        }
        WM_DPICHANGED => dpi_changed(state, hwnd, wp, lparam),
        WM_ERASEBKGND => return Some(LRESULT(1)),
        WM_PAINT => {
            // Nothing is drawn with GDI; validating stops WM_PAINT from repeating.
            // SAFETY: a window owned by this thread; a null rect validates the client area.
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            state.drive_modal(FrameWait::None);
        }
        WM_ENTERSIZEMOVE | WM_ENTERMENULOOP | WM_EXITSIZEMOVE | WM_EXITMENULOOP => {
            modal_loop(state, hwnd, msg);
        }
        WM_TIMER if wp == MODAL_TIMER_ID => state.drive_modal(FrameWait::None),
        WM_TIMER if wp == DRAG_TIMER_ID => drag_tick(state),
        WM_CLOSE => state.push(WindowEvent::CloseRequested),
        _ if state.custom_frame => return custom_frame_message(state, hwnd, msg, wparam, lparam),
        _ => return None,
    }
    Some(LRESULT(0))
}

pub(super) extern "system" fn wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        // SAFETY: plain query; no pointers.
        let detached = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } == 0;
        // SAFETY: plain query of this thread's message state.
        let fresh = detached && !unsafe { InSendMessage() }.as_bool();
        let creating = if fresh {
            CREATING.with(|c| c.replace(ptr::null()))
        } else {
            ptr::null()
        };
        if creating.is_null() {
            // A spoof (see "Spoofable messages"): lParam may point anywhere, so it is not
            // handed to DefWindowProcW either. The result is ignored for a live window.
            return LRESULT(0);
        }
        // SAFETY: a window of this thread; `creating` is the live `State` of the
        // `Window::create` that is waiting in CreateWindowExW for this window.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, creating as isize) };
        // SAFETY: forwarding the original arguments of the system's own WM_NCCREATE.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: GWLP_USERDATA holds either 0 or the `State` stored in WM_NCCREATE, which lives
    // until WM_NCDESTROY clears it (or until Drop detaches it).
    let state = unsafe { (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State).as_ref() };
    let Some(state) = state else {
        // SAFETY: forwarding the original arguments.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    if msg == WM_NCDESTROY {
        // Possibly spoofed (see "Spoofable messages"): detaching is safe either way.
        state.destroyed.set(true);
        state.wake.detach();
        // SAFETY: a window of this thread; after this the state is unreachable from here.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        // SAFETY: forwarding the original arguments.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    match handle(state, hwnd, msg, wparam, lparam) {
        Some(result) => result,
        // SAFETY: forwarding the original arguments.
        None => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
