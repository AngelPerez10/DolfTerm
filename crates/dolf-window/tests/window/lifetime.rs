//! Creating, closing and destroying, spoofed messages included.

use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use dolf_window::{App, Control, Show, Window, WindowEvent, WindowOptions, run};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, PostMessageW, SIZE_RESTORED,
    SMTO_BLOCK, SendMessageTimeoutW, SendMessageW, SetWindowLongPtrW, WM_CHAR, WM_CLOSE,
    WM_COPYDATA, WM_DESTROY, WM_ENTERSIZEMOVE, WM_NCCREATE, WM_NCDESTROY, WM_SIZE,
};

use super::chrome::{ICON_BIG, ICON_SMALL, WM_GETICON, chrome_options};
use super::support::{
    DEADLINE, Recorder, SENTINEL, TIMEOUT, Watchdog, assert_owned, hidden_window, is_window, post,
    post_marker, send, send_copydata_same_thread, send_from_other_thread,
};

#[test]
fn copydata_is_ignored() {
    let payload = *b"not for us";
    let window = hidden_window();
    let hwnd = window.hwnd();
    let watchdog = Watchdog::new(hwnd);
    send_copydata_same_thread(hwnd, &payload);
    // Posting WM_COPYDATA is refused by the system; it must not get through either way.
    assert_owned(hwnd);
    // SAFETY: the window belongs to this process; the message carries no pointer.
    let _ = unsafe {
        PostMessageW(
            Some(HWND(hwnd as *mut _)),
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(0),
        )
    };
    // Cross-thread send (marshalled by the system) while the loop pumps; the sender posts the
    // sentinel only after the window procedure returned.
    let sender = thread::spawn(move || {
        assert_owned(hwnd);
        let data = COPYDATASTRUCT {
            dwData: 8,
            cbData: u32::try_from(payload.len()).unwrap(),
            lpData: payload.as_ptr() as *mut _,
        };
        let mut result = usize::MAX;
        // SAFETY: the window belongs to this process; the struct lives across the call.
        let sent = unsafe {
            SendMessageTimeoutW(
                HWND(hwnd as *mut _),
                WM_COPYDATA,
                WPARAM(0),
                LPARAM(std::ptr::from_ref(&data) as isize),
                SMTO_BLOCK,
                3000,
                Some(&raw mut result),
            )
        };
        assert_ne!(sent.0, 0, "the window did not process the message");
        post_marker(hwnd, SENTINEL);
        result
    });
    let mut app = Recorder::default();
    run(&window, &mut app).unwrap();
    drop(watchdog);
    assert_eq!(sender.join().unwrap(), 0, "WM_COPYDATA must not be handled");
    assert!(!app.timed_out);
    assert_eq!(app.events, []);
}

#[test]
fn close_request_does_not_destroy_until_exit() {
    struct Closer {
        hwnd: isize,
        close_requests: u32,
        alive_after_idle: bool,
        timed_out: bool,
    }
    impl App for Closer {
        fn event(&mut self, window: &Window, event: WindowEvent) -> Control {
            match event {
                WindowEvent::CloseRequested => {
                    self.close_requests += 1;
                    post_marker(window.hwnd(), SENTINEL);
                    Control::Idle
                }
                WindowEvent::Marker(SENTINEL) => {
                    self.alive_after_idle = is_window(self.hwnd);
                    Control::Exit
                }
                WindowEvent::Marker(TIMEOUT) => {
                    self.timed_out = true;
                    Control::Exit
                }
                _ => Control::Idle,
            }
        }
        fn frame(&mut self, _window: &Window) -> Control {
            Control::Idle
        }
        fn frame_waitable(&self) -> Option<isize> {
            None
        }
    }
    let window = hidden_window();
    let hwnd = window.hwnd();
    let watchdog = Watchdog::new(hwnd);
    post(hwnd, WM_CLOSE, 0, 0);
    let mut app = Closer {
        hwnd,
        close_requests: 0,
        alive_after_idle: false,
        timed_out: false,
    };
    run(&window, &mut app).unwrap();
    drop(watchdog);
    assert!(!app.timed_out);
    assert_eq!(app.close_requests, 1);
    assert!(app.alive_after_idle, "WM_CLOSE alone must not destroy");
    assert!(!is_window(hwnd), "Exit destroys the window");
}

#[test]
fn close_from_the_app_ends_the_loop() {
    struct CloseNow;
    impl App for CloseNow {
        fn event(&mut self, window: &Window, _event: WindowEvent) -> Control {
            window.close();
            Control::Idle
        }
        fn frame(&mut self, _window: &Window) -> Control {
            Control::Idle
        }
        fn frame_waitable(&self) -> Option<isize> {
            None
        }
    }
    let window = hidden_window();
    let hwnd = window.hwnd();
    let watchdog = Watchdog::new(hwnd);
    post_marker(hwnd, 5);
    run(&window, &mut CloseNow).unwrap();
    drop(watchdog);
    assert!(!is_window(hwnd));
}

#[test]
fn invalid_options_are_rejected() {
    let zero = WindowOptions {
        title: String::new(),
        client_dip: (0, 300),
        show: Show::Hidden,
        custom_frame: false,
        icon_resource: None,
        test_commands: false,
    };
    assert!(Window::create(&zero).is_err());
    let nul = WindowOptions {
        title: "a\0b".into(),
        client_dip: (400, 300),
        show: Show::Hidden,
        custom_frame: false,
        icon_resource: None,
        test_commands: false,
    };
    assert!(Window::create(&nul).is_err());
}

fn user_data(hwnd: isize) -> isize {
    // SAFETY: plain query on a window handle; an invalid one returns 0.
    unsafe { GetWindowLongPtrW(HWND(hwnd as *mut _), GWLP_USERDATA) }
}

#[test]
fn spoofed_destroy_keeps_the_window_alive_and_drop_destroys_it() {
    // Any same-user process can post WM_DESTROY. It must not end the loop or make Drop skip
    // the cleanup (which would free the state while GWLP_USERDATA still points at it).
    let window = hidden_window();
    let hwnd = window.hwnd();
    let watchdog = Watchdog::new(hwnd);
    post(hwnd, WM_DESTROY, 0, 0);
    post(hwnd, WM_CHAR, usize::from(b'a'), 0);
    post_marker(hwnd, SENTINEL);
    let mut app = Recorder::default();
    run(&window, &mut app).unwrap();
    drop(watchdog);
    drop(window);
    let alive = is_window(hwnd);
    let dangling = alive && user_data(hwnd) != 0;
    if alive {
        // Detach whatever is left before failing, so no later message reaches freed memory.
        // SAFETY: a window of this thread; storing 0 makes the procedure fall through.
        unsafe {
            SetWindowLongPtrW(HWND(hwnd as *mut _), GWLP_USERDATA, 0);
            let _ = DestroyWindow(HWND(hwnd as *mut _));
        }
    }
    assert!(!dangling, "GWLP_USERDATA still points at the freed state");
    assert!(!alive, "Drop left the window alive");
    assert!(
        !app.timed_out,
        "the loop stopped delivering after a spoofed WM_DESTROY"
    );
    assert_eq!(app.events, [WindowEvent::Text('a')]);
}

#[test]
fn spoofed_ncdestroy_ends_the_loop_and_drop_destroys_the_window() {
    // A posted WM_NCDESTROY detaches the state; the loop must notice and return (instead of
    // pumping a window that can no longer queue events), and Drop must still destroy it.
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let window = hidden_window();
        let hwnd = window.hwnd();
        post(hwnd, WM_NCDESTROY, 0, 0);
        let mut app = Recorder::default();
        run(&window, &mut app).unwrap();
        drop(window);
        tx.send(is_window(hwnd)).unwrap();
    });
    let alive = rx
        .recv_timeout(DEADLINE)
        .expect("run did not return after a spoofed WM_NCDESTROY");
    assert!(!alive, "Drop left the window alive");
}

#[test]
fn a_second_nccreate_does_not_replace_the_state() {
    let window = hidden_window();
    let hwnd = window.hwnd();
    let before = user_data(hwnd);
    assert_ne!(before, 0);
    let bogus = CREATESTRUCTW {
        lpCreateParams: std::ptr::dangling_mut(),
        ..Default::default()
    };
    assert_owned(hwnd);
    // SAFETY: a window of this thread; `bogus` outlives the synchronous send.
    unsafe {
        SendMessageW(
            HWND(hwnd as *mut _),
            WM_NCCREATE,
            Some(WPARAM(0)),
            Some(LPARAM(std::ptr::from_ref(&bogus) as isize)),
        );
    }
    let after = user_data(hwnd);
    if after != before {
        // Put the real state back before failing, so Drop frees it and nothing dangles.
        // SAFETY: a window of this thread; `before` is its live state.
        unsafe { SetWindowLongPtrW(HWND(hwnd as *mut _), GWLP_USERDATA, before) };
    }
    assert_eq!(after, before, "WM_NCCREATE replaced the window state");
    // A spoofed WM_NCCREATE may carry any lParam; it must not be dereferenced.
    // SAFETY: a window of this thread; no pointers are passed.
    unsafe {
        SendMessageW(
            HWND(hwnd as *mut _),
            WM_NCCREATE,
            Some(WPARAM(0)),
            Some(LPARAM(0)),
        )
    };
    assert_eq!(user_data(hwnd), before);
    let watchdog = Watchdog::new(hwnd);
    post(hwnd, WM_CHAR, usize::from(b'z'), 0);
    post_marker(hwnd, SENTINEL);
    let mut app = Recorder::default();
    run(&window, &mut app).unwrap();
    drop(watchdog);
    assert!(!app.timed_out);
    assert_eq!(app.events, [WindowEvent::Text('z')]);
}

#[test]
fn panic_in_a_modal_tick_unwinds_out_of_run() {
    struct Boom {
        timed_out: bool,
    }
    impl App for Boom {
        fn event(&mut self, _window: &Window, event: WindowEvent) -> Control {
            match event {
                WindowEvent::Resized { .. } => panic!("modal boom"),
                WindowEvent::Marker(TIMEOUT) => {
                    self.timed_out = true;
                    Control::Exit
                }
                _ => Control::Idle,
            }
        }
        fn frame(&mut self, _window: &Window) -> Control {
            Control::Idle
        }
        fn frame_waitable(&self) -> Option<isize> {
            None
        }
    }
    let window = hidden_window();
    let hwnd = window.hwnd();
    let watchdog = Watchdog::new(hwnd);
    // Plays the modal size/move loop from another thread (see `live_resize_renders_...`): the
    // WM_SIZE is handled inside the modal interval, so the app is ticked from the window
    // procedure and panics there.
    let mover = thread::spawn(move || {
        send_from_other_thread(hwnd, WM_ENTERSIZEMOVE, 0);
        send_from_other_thread(hwnd, WM_SIZE, SIZE_RESTORED as usize);
    });
    let mut app = Boom { timed_out: false };
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| run(&window, &mut app)));
    drop(watchdog);
    mover.join().unwrap();
    assert!(!app.timed_out);
    let payload = outcome.expect_err("run returned instead of unwinding");
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"modal boom"));
}

#[test]
fn missing_icon_resource_is_not_fatal() {
    // The test binary has no icon resource: the window opens without an icon.
    let window = Window::create(&WindowOptions {
        icon_resource: Some(1),
        ..chrome_options()
    })
    .expect("a missing icon is not fatal");
    assert_eq!(send(window.hwnd(), WM_GETICON, ICON_BIG, 0), 0);
    assert_eq!(send(window.hwnd(), WM_GETICON, ICON_SMALL, 0), 0);
    let zero = WindowOptions {
        icon_resource: Some(0),
        ..chrome_options()
    };
    assert!(Window::create(&zero).is_err(), "resource id 0 is not an id");
}

/// Waits (until `ended` is set or 15 s pass) for the `#32770` dialog owned by `owner` on
/// `ui_thread`, then cancels it with a message posted to that dialog (a window of this process).
fn cancel_owned_dialog(owner: isize, ui_thread: u32, ended: &AtomicBool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, GW_OWNER, GetClassNameW, GetWindow, IDCANCEL, WM_COMMAND,
    };
    use windows::core::BOOL;

    unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the `&mut (isize, isize)` passed by `find`, alive for the call.
        let state = unsafe { &mut *(lparam.0 as *mut (isize, isize)) };
        let mut class = [0_u16; 16];
        // SAFETY: plain queries on a window of the enumerated thread; the buffer is local.
        let (len, owner) = unsafe {
            (
                GetClassNameW(hwnd, &mut class),
                GetWindow(hwnd, GW_OWNER).map_or(0, |h| h.0 as isize),
            )
        };
        let len = usize::try_from(len).unwrap_or(0);
        if String::from_utf16_lossy(&class[..len]) == "#32770" && owner == state.0 {
            state.1 = hwnd.0 as isize;
            return BOOL(0);
        }
        BOOL(1)
    }

    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(15) && !ended.load(Ordering::SeqCst) {
        let mut state = (owner, 0_isize);
        // SAFETY: `visit` only reads `state`, which outlives the synchronous enumeration.
        unsafe {
            let _ = EnumThreadWindows(ui_thread, Some(visit), LPARAM(&raw mut state as isize));
        }
        if state.1 != 0 {
            post(state.1, WM_COMMAND, IDCANCEL.0 as usize, 0);
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    false
}

#[test]
fn folder_picker_cancel_returns_none() {
    use windows::Win32::System::Threading::GetCurrentThreadId;

    let window = hidden_window();
    let hwnd = window.hwnd();
    // SAFETY: plain query of the calling thread's id.
    let ui_thread = unsafe { GetCurrentThreadId() };
    let ended = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&ended);
    let helper = thread::spawn(move || cancel_owned_dialog(hwnd, ui_thread, &flag));
    let picked = window.pick_folder(None);
    ended.store(true, Ordering::SeqCst);
    let cancelled = helper.join().unwrap();
    assert!(cancelled, "the dialog was never found and cancelled");
    assert_eq!(picked, None);
}
