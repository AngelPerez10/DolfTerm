//! What the app does while the user moves the window: the move must never wait for a frame.

use std::ffi::c_void;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use dolf_window::{App, Control, Window, WindowEvent, run};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::System::Threading::{CreateEventW, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos, WM_ENTERMENULOOP, WM_ENTERSIZEMOVE,
    WM_EXITMENULOOP, WM_EXITSIZEMOVE, WM_NULL,
};

use crate::support::{
    SENTINEL, TIMEOUT, Watchdog, assert_owned, hidden_window, post_marker, record, send,
    send_from_other_thread,
};

/// The frame-latency waitable of a swap chain that is not ready for a frame until `set`.
struct FrameEvent(isize);

impl FrameEvent {
    fn new() -> Self {
        // SAFETY: no attributes and no name; the handle is closed in `Drop`.
        let handle = unsafe { CreateEventW(None, true, false, None) }.expect("CreateEventW");
        Self(handle.0 as isize)
    }

    fn set(raw: isize) {
        // SAFETY: the event outlives the test's threads, which are joined before it is dropped.
        unsafe { SetEvent(HANDLE(raw as *mut c_void)) }.expect("SetEvent");
    }
}

impl Drop for FrameEvent {
    fn drop(&mut self) {
        // SAFETY: the handle came from `CreateEventW` and is closed once.
        let _ = unsafe { CloseHandle(HANDLE(self.0 as *mut c_void)) };
    }
}

/// Asks for a frame on every wake and size, as the terminal does when text arrives.
struct Busy {
    waitable: isize,
    drawn: mpsc::Sender<()>,
    timed_out: bool,
}

impl App for Busy {
    fn event(&mut self, _window: &Window, event: WindowEvent) -> Control {
        match event {
            WindowEvent::Wake | WindowEvent::Resized { .. } => Control::Redraw,
            WindowEvent::Marker(SENTINEL) => Control::Exit,
            WindowEvent::Marker(TIMEOUT) => {
                self.timed_out = true;
                Control::Exit
            }
            _ => Control::Idle,
        }
    }

    fn frame(&mut self, _window: &Window) -> Control {
        let _ = self.drawn.send(());
        Control::Idle
    }

    fn frame_waitable(&self) -> Option<isize> {
        Some(self.waitable)
    }
}

/// Runs a [`Busy`] app while `steps` plays the modal loop from another thread; returns what
/// `steps` measured.
fn during_a_move<R: Send + 'static>(
    steps: impl FnOnce(&Window, isize, mpsc::Receiver<()>) -> thread::JoinHandle<R>,
) -> R {
    let ready = FrameEvent::new();
    let window = hidden_window();
    let watchdog = Watchdog::new(window.hwnd());
    let (drawn, frames) = mpsc::channel();
    let mover = steps(&window, ready.0, frames);
    let mut app = Busy {
        waitable: ready.0,
        drawn,
        timed_out: false,
    };
    let ended = run(&window, &mut app);
    drop(watchdog);
    // Before any check: the other thread uses the event, which must outlive it.
    let measured = mover.join();
    ended.unwrap();
    assert!(!app.timed_out);
    measured.unwrap()
}

#[test]
fn text_arriving_during_a_move_does_not_hold_the_window() {
    let (moving, drew) = during_a_move(|window, ready, frames| {
        let (hwnd, waker) = (window.hwnd(), window.waker());
        thread::spawn(move || {
            send_from_other_thread(hwnd, WM_ENTERSIZEMOVE, 0);
            let start = Instant::now();
            for _ in 0..20 {
                waker.wake();
                // Answered only once the window's thread is free, like the next mouse move.
                send_from_other_thread(hwnd, WM_NULL, 0);
                thread::sleep(Duration::from_millis(1));
            }
            let moving = start.elapsed();
            // The frame was only put off, not lost: `run` still owes it.
            FrameEvent::set(ready);
            let drew = frames.recv_timeout(Duration::from_secs(2)).is_ok();
            send_from_other_thread(hwnd, WM_EXITSIZEMOVE, 0);
            post_marker(hwnd, SENTINEL);
            (moving, drew)
        })
    });
    assert!(
        moving < Duration::from_millis(400),
        "20 steps of the move took {moving:?}: they waited for frames"
    );
    assert!(drew, "the pending frame was never drawn");
}

#[test]
fn only_the_end_of_a_move_is_reported() {
    let events = record(|window| {
        send(window.hwnd(), WM_ENTERMENULOOP, 0, 0);
        send(window.hwnd(), WM_EXITMENULOOP, 0, 0);
        send(window.hwnd(), WM_ENTERSIZEMOVE, 0, 0);
        send(window.hwnd(), WM_EXITSIZEMOVE, 0, 0);
    });
    assert_eq!(events, [WindowEvent::MoveEnded { crossed: false }]);
}

/// A new size needs its frame at once, or the new area shows nothing until the next tick.
#[test]
fn a_new_size_still_waits_for_its_frame() {
    let resizing = during_a_move(|window, _, _| {
        let hwnd = window.hwnd();
        thread::spawn(move || {
            send_from_other_thread(hwnd, WM_ENTERSIZEMOVE, 0);
            assert_owned(hwnd);
            let start = Instant::now();
            // SAFETY: a window of this process; no pointers. The call returns after the owning
            // thread handled the resulting messages.
            unsafe {
                SetWindowPos(
                    HWND(hwnd as *mut _),
                    None,
                    0,
                    0,
                    500,
                    400,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                )
            }
            .unwrap();
            let resizing = start.elapsed();
            send_from_other_thread(hwnd, WM_EXITSIZEMOVE, 0);
            post_marker(hwnd, SENTINEL);
            resizing
        })
    });
    assert!(
        resizing >= Duration::from_millis(30),
        "the resize returned after {resizing:?}, without waiting for its frame"
    );
}
