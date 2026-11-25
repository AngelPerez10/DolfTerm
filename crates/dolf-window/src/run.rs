//! The run loop: no work at idle, frames paced by the app's waitable.

use std::ffi::c_void;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
    PeekMessageW, QS_ALLINPUT, TranslateMessage, WM_QUIT, WaitMessage,
};

use crate::{Control, Window, WindowError, WindowEvent};

const INFINITE: u32 = u32::MAX;

/// The application driven by [`run`].
pub trait App {
    /// Handles one window event.
    fn event(&mut self, window: &Window, event: WindowEvent) -> Control;
    /// Draws a frame; called after an `event` or `frame` returned [`Control::Redraw`], once the
    /// waitable (if any) is signalled.
    fn frame(&mut self, window: &Window) -> Control;
    /// A waitable handle (e.g. a swap chain's frame-latency waitable) that paces frames, or
    /// `None` to draw without waiting.
    fn frame_waitable(&self) -> Option<isize>;
}

/// Runs the message loop of `window` until the app returns [`Control::Exit`] (the window is
/// then destroyed), the window is destroyed, or the thread receives `WM_QUIT`.
///
/// At idle the thread blocks in `WaitMessage`; with a frame pending it blocks in
/// `MsgWaitForMultipleObjectsEx` on the app's waitable and the message queue together. Must be
/// called on the thread that created `window` (guaranteed: `Window` is not `Send`).
///
/// # Errors
/// `Win32` when waiting fails (e.g. the waitable handle is invalid).
pub fn run(window: &Window, app: &mut impl App) -> Result<(), WindowError> {
    let mut redraw = false;
    loop {
        if pump(window, app, &mut redraw) == Flow::Stop {
            return Ok(());
        }
        if !redraw {
            // SAFETY: no arguments; blocks until a new message arrives in this thread's queue.
            unsafe { WaitMessage() }.map_err(|e| WindowError::win32("WaitMessage", &e))?;
            continue;
        }
        let ready = match app.frame_waitable() {
            None => true,
            Some(handle) => {
                let handles = [HANDLE(handle as *mut c_void)];
                // SAFETY: the slice outlives the call; an invalid handle only makes it fail.
                // MWMO_INPUTAVAILABLE also returns for input that is queued but already seen.
                let r = unsafe {
                    MsgWaitForMultipleObjectsEx(
                        Some(&handles),
                        INFINITE,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    )
                };
                if r == WAIT_OBJECT_0 {
                    true
                } else if r.0 == WAIT_OBJECT_0.0 + 1 {
                    false // messages first; the frame stays pending
                } else {
                    return Err(WindowError::last_error("MsgWaitForMultipleObjectsEx"));
                }
            }
        };
        if ready {
            redraw = false;
            match app.frame(window) {
                Control::Idle => {}
                Control::Redraw => redraw = true,
                Control::Exit => {
                    window.close();
                    return Ok(());
                }
            }
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Flow {
    Continue,
    Stop,
}

/// Dispatches every queued message and delivers the resulting events.
fn pump(window: &Window, app: &mut impl App, redraw: &mut bool) -> Flow {
    let mut msg = MSG::default();
    loop {
        // Sent messages are dispatched inside PeekMessageW itself; deliver what they queued.
        if deliver(window, app, redraw) == Flow::Stop {
            return Flow::Stop;
        }
        // SAFETY: valid out pointer; a null window filter takes every message of this thread.
        if !unsafe { PeekMessageW(&raw mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            return Flow::Continue;
        }
        if msg.message == WM_QUIT {
            window.close();
            return Flow::Stop;
        }
        // SAFETY: `msg` was just filled by PeekMessageW. TranslateMessage's result only says
        // whether a character message was generated.
        unsafe {
            let _ = TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }
}

/// Hands the queued events to the app, stopping at `Exit` or once the window is destroyed.
fn deliver(window: &Window, app: &mut impl App, redraw: &mut bool) -> Flow {
    loop {
        if window.state().destroyed() {
            return Flow::Stop;
        }
        let Some(event) = window.state().pop() else {
            return Flow::Continue;
        };
        match app.event(window, event) {
            Control::Idle => {}
            Control::Redraw => *redraw = true,
            Control::Exit => {
                window.close();
                return Flow::Stop;
            }
        }
    }
}
