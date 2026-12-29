//! Focus, size, DPI and title.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;

use dolf_window::{App, Control, Window, WindowEvent, run};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowRect, PostMessageW, SIZE_MINIMIZED, SIZE_RESTORED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOZORDER, SendMessageW, SetWindowPos, WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE,
    WM_KILLFOCUS, WM_SETFOCUS, WM_SIZE,
};

use super::support::{
    SENTINEL, TIMEOUT, Watchdog, assert_owned, hidden_window, post, post_marker, record,
    send_from_other_thread, window_text,
};

#[test]
fn focus_changes_are_reported() {
    let events = record(|w| {
        post(w.hwnd(), WM_SETFOCUS, 0, 0);
        post(w.hwnd(), WM_KILLFOCUS, 0, 0);
    });
    assert_eq!(
        events,
        [WindowEvent::Focus(true), WindowEvent::Focus(false)]
    );
}

#[test]
fn minimize_is_not_a_resize() {
    let events = record(|w| {
        post(w.hwnd(), WM_SIZE, SIZE_MINIMIZED as usize, 0);
        post(
            w.hwnd(),
            WM_SIZE,
            SIZE_RESTORED as usize,
            0x12C | (0xC8 << 16),
        );
    });
    assert_eq!(
        events,
        [
            WindowEvent::Minimized,
            WindowEvent::Resized {
                width_px: 300,
                height_px: 200
            }
        ]
    );
}

#[test]
fn dpi_change_applies_the_suggested_rect() {
    let suggested = RECT {
        left: 10,
        top: 20,
        right: 10 + 640,
        bottom: 20 + 480,
    };
    let events = record(|w| {
        assert_owned(w.hwnd());
        // Sent on this thread (as the system does), so the RECT outlives the call.
        // SAFETY: the window belongs to this thread; lParam points to a live RECT.
        unsafe {
            SendMessageW(
                HWND(w.hwnd() as *mut _),
                WM_DPICHANGED,
                Some(WPARAM(0x90 | (0x90 << 16))),
                Some(LPARAM(std::ptr::from_ref(&suggested) as isize)),
            );
        }
        let mut rect = RECT::default();
        // SAFETY: valid window owned by this thread and a valid out pointer.
        unsafe { GetWindowRect(HWND(w.hwnd() as *mut _), &raw mut rect) }.unwrap();
        assert_eq!(rect, suggested);
    });
    assert_eq!(events.first(), Some(&WindowEvent::DpiChanged { dpi: 144 }));
}

/// Another program of the user can send this message with any rectangle.
#[test]
fn a_dpi_change_with_an_impossible_rect_is_safe() {
    let suggested = RECT {
        left: i32::MIN,
        top: i32::MIN,
        right: i32::MAX,
        bottom: i32::MAX,
    };
    let events = record(|w| {
        assert_owned(w.hwnd());
        // SAFETY: the window belongs to this thread; lParam points to a live RECT.
        unsafe {
            SendMessageW(
                HWND(w.hwnd() as *mut _),
                WM_DPICHANGED,
                Some(WPARAM(0x90 | (0x90 << 16))),
                Some(LPARAM(std::ptr::from_ref(&suggested) as isize)),
            );
        }
    });
    assert_eq!(events.first(), Some(&WindowEvent::DpiChanged { dpi: 144 }));
}

#[test]
fn posted_dpi_change_is_refused() {
    // WM_DPICHANGED carries a pointer; the system refuses to queue it, so its lParam always
    // comes from a synchronous send.
    let events = record(|w| {
        assert_owned(w.hwnd());
        // SAFETY: the window belongs to this process; the bogus pointer is never queued.
        let posted = unsafe {
            PostMessageW(
                Some(HWND(w.hwnd() as *mut _)),
                WM_DPICHANGED,
                WPARAM(0x90 | (0x90 << 16)),
                LPARAM(0x10),
            )
        };
        assert!(posted.is_err());
    });
    assert_eq!(events, []);
}

#[test]
fn client_size_follows_dpi_and_windows_coexist() {
    let a = hidden_window();
    let b = hidden_window();
    assert_ne!(a.hwnd(), b.hwnd());
    let dpi = a.dpi();
    assert!(dpi >= 96);
    let expect = |dip: u32| (dip * dpi + 48) / 96;
    assert_eq!(a.client_size_px(), (expect(400), expect(300)));
    assert_eq!(b.client_size_px(), a.client_size_px());
}

#[test]
fn set_title_replaces_the_window_text() {
    let w = hidden_window();
    assert_eq!(window_text(w.hwnd()), "dolf-window test");
    w.set_title("cmd - é 日本");
    assert_eq!(window_text(w.hwnd()), "cmd - é 日本");
    // A NUL ends the title instead of failing.
    w.set_title("before\0after");
    assert_eq!(window_text(w.hwnd()), "before");
    w.set_title("");
    assert_eq!(window_text(w.hwnd()), "");
}

#[test]
fn live_resize_renders_synchronously() {
    struct Live {
        frames: Arc<AtomicU32>,
        timed_out: bool,
    }
    impl App for Live {
        fn event(&mut self, _window: &Window, event: WindowEvent) -> Control {
            match event {
                WindowEvent::Resized { .. } => Control::Redraw,
                WindowEvent::Marker(SENTINEL) => Control::Exit,
                WindowEvent::Marker(TIMEOUT) => {
                    self.timed_out = true;
                    Control::Exit
                }
                _ => Control::Idle,
            }
        }
        fn frame(&mut self, _window: &Window) -> Control {
            self.frames.fetch_add(1, Ordering::SeqCst);
            Control::Idle
        }
        fn frame_waitable(&self) -> Option<isize> {
            None
        }
    }
    let window = hidden_window();
    let hwnd = window.hwnd();
    let watchdog = Watchdog::new(hwnd);
    let frames = Arc::new(AtomicU32::new(0));
    let seen = Arc::clone(&frames);
    // Plays the part of the modal size/move loop from another thread: the window's thread
    // handles each message synchronously, so the frame count read before WM_EXITSIZEMOVE shows
    // whether the app drew inside the loop.
    let mover = thread::spawn(move || {
        send_from_other_thread(hwnd, WM_ENTERSIZEMOVE, 0);
        let mut during = Vec::new();
        for (w, h) in [(500, 400), (520, 410), (540, 420)] {
            assert_owned(hwnd);
            // SAFETY: a window of this process; no pointers. Without SWP_ASYNCWINDOWPOS the
            // call returns after the owning thread handled the resulting messages.
            unsafe {
                SetWindowPos(
                    HWND(hwnd as *mut _),
                    None,
                    0,
                    0,
                    w,
                    h,
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                )
            }
            .unwrap();
            during.push(seen.load(Ordering::SeqCst));
        }
        send_from_other_thread(hwnd, WM_EXITSIZEMOVE, 0);
        post_marker(hwnd, SENTINEL);
        during
    });
    let mut app = Live {
        frames: Arc::clone(&frames),
        timed_out: false,
    };
    run(&window, &mut app).unwrap();
    drop(watchdog);
    let during = mover.join().unwrap();
    assert!(!app.timed_out);
    assert_eq!(during, [1, 2, 3], "one synchronous frame per size step");
}

#[test]
fn dpi_change_without_rect_is_safe() {
    let events = record(|w| {
        assert_owned(w.hwnd());
        // SAFETY: the window belongs to this thread; a null lParam must be tolerated.
        unsafe {
            SendMessageW(
                HWND(w.hwnd() as *mut _),
                WM_DPICHANGED,
                Some(WPARAM(0x90 | (0x90 << 16))),
                Some(LPARAM(0)),
            );
        }
    });
    assert_eq!(events, [WindowEvent::DpiChanged { dpi: 144 }]);
}
