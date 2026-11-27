//! Integration tests of `dolf-window`.
//!
//! Every test creates its own hidden window and runs `run()` on its own thread (windows have
//! thread affinity). Input is simulated only with `PostMessageW`/`SendMessageW` to a window this
//! process owns (checked before every send); nothing injects global input. Every test is bounded
//! by a watchdog that posts a timeout marker, so a broken loop fails instead of hanging.
#![allow(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use dolf_window::{
    App, CaptionButton, ChromeRegions, Control, KeyInput, KeyMods, MouseButton, MouseButtons,
    RectPx, ResizeCursor, Window, WindowEvent, WindowOptions, run,
};
use windows::Win32::Foundation::{FILETIME, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentProcessId, GetCurrentThread, GetThreadTimes, SetEvent,
};
use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_DBLCLKS, DestroyWindow, EnableMenuItem, GCL_STYLE, GWL_STYLE, GWLP_USERDATA,
    GetClassLongPtrW, GetSystemMenu, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindow, MF_BYCOMMAND, MF_GRAYED, MINMAXINFO,
    NCCALCSIZE_PARAMS, PostMessageW, RegisterWindowMessageW, SC_CLOSE, SIZE_MINIMIZED,
    SIZE_RESTORED, SM_CXFRAME, SM_CXPADDEDBORDER, SMTO_BLOCK, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOZORDER, SendMessageTimeoutW, SendMessageW, SetWindowLongPtrW, SetWindowPos,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_COPYDATA, WM_DESTROY, WM_DPICHANGED, WM_ENTERSIZEMOVE,
    WM_EXITSIZEMOVE, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCCREATE, WM_NCDESTROY, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SETFOCUS, WM_SIZE, WM_SYSCHAR, WM_SYSKEYDOWN,
};
use windows::core::w;

/// Marker value that ends a test run once everything posted before it was handled.
const SENTINEL: u32 = 1;
/// Marker value posted by the watchdog when a test overruns its deadline.
const TIMEOUT: u32 = 0xDEAD;
const DEADLINE: Duration = Duration::from_secs(5);

const VK_LEFT: u16 = 0x25;
const VK_F4: u16 = 0x73;
/// Bit 29 of a key message's lParam: the Alt key was down (context code).
const ALT_CONTEXT: isize = 1 << 29;
/// Bit 30 of a key message's lParam: the key was already down (auto-repeat).
const PREVIOUS_STATE: isize = 1 << 30;

fn hidden_options() -> WindowOptions {
    WindowOptions {
        title: "dolf-window test".into(),
        client_dip: (400, 300),
        visible: false,
        custom_frame: false,
        icon_resource: None,
        test_commands: false,
    }
}

fn hidden_window() -> Window {
    Window::create(&hidden_options()).expect("create window")
}

fn marker_message() -> u32 {
    // SAFETY: the argument is a valid NUL-terminated wide string literal.
    let id = unsafe { RegisterWindowMessageW(w!("DolfTerm.MetricsMark")) };
    assert_ne!(id, 0);
    id
}

fn is_window(hwnd: isize) -> bool {
    // SAFETY: plain query on a window handle; an invalid one returns FALSE.
    unsafe { IsWindow(Some(HWND(hwnd as *mut _))) }.as_bool()
}

/// Panics unless `hwnd` is a live window owned by this process.
fn assert_owned(hwnd: isize) {
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: plain queries on a window handle; an invalid handle only makes them fail.
    unsafe {
        assert!(IsWindow(Some(hwnd)).as_bool(), "window is gone");
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&raw mut pid));
        assert_eq!(
            pid,
            GetCurrentProcessId(),
            "refusing to post to a foreign window"
        );
    }
}

fn post(hwnd: isize, msg: u32, wparam: usize, lparam: isize) {
    assert_owned(hwnd);
    // SAFETY: the window belongs to this process; the message carries no pointers it outlives.
    unsafe {
        PostMessageW(
            Some(HWND(hwnd as *mut _)),
            msg,
            WPARAM(wparam),
            LPARAM(lparam),
        )
    }
    .expect("PostMessageW");
}

fn post_marker(hwnd: isize, value: u32) {
    post(hwnd, marker_message(), value as usize, 0);
}

/// Posts `TIMEOUT` to the window unless dropped (i.e. the test finished) before the deadline.
struct Watchdog {
    done: Option<mpsc::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Watchdog {
    fn new(hwnd: isize) -> Self {
        let (done, rx) = mpsc::channel::<()>();
        let thread = thread::spawn(move || {
            if rx.recv_timeout(DEADLINE) == Err(mpsc::RecvTimeoutError::Timeout) {
                post_marker(hwnd, TIMEOUT);
            }
        });
        Self {
            done: Some(done),
            thread: Some(thread),
        }
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        drop(self.done.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Records every event until the sentinel (or the timeout) marker arrives.
#[derive(Default)]
struct Recorder {
    events: Vec<WindowEvent>,
    timed_out: bool,
}

impl App for Recorder {
    fn event(&mut self, _window: &Window, event: WindowEvent) -> Control {
        match event {
            WindowEvent::Marker(SENTINEL) => Control::Exit,
            WindowEvent::Marker(TIMEOUT) => {
                self.timed_out = true;
                Control::Exit
            }
            e => {
                self.events.push(e);
                Control::Idle
            }
        }
    }

    fn frame(&mut self, _window: &Window) -> Control {
        Control::Idle
    }

    fn frame_waitable(&self) -> Option<isize> {
        None
    }
}

/// Lets `send` post messages to a fresh window, appends the sentinel and pumps until it arrives.
fn record(send: impl FnOnce(&Window)) -> Vec<WindowEvent> {
    record_in(hidden_window(), send)
}

/// [`record`] with a window of the caller's choosing.
#[allow(clippy::needless_pass_by_value)] // the window is dropped (destroyed) at the end
fn record_in(window: Window, send: impl FnOnce(&Window)) -> Vec<WindowEvent> {
    let hwnd = window.hwnd();
    let watchdog = Watchdog::new(hwnd);
    send(&window);
    post_marker(hwnd, SENTINEL);
    let mut app = Recorder::default();
    run(&window, &mut app).expect("run");
    drop(watchdog);
    assert!(!app.timed_out, "test overran its deadline");
    app.events
}

fn keys(events: &[WindowEvent]) -> Vec<KeyInput> {
    events
        .iter()
        .filter_map(|e| match e {
            WindowEvent::Key(k) => Some(*k),
            _ => None,
        })
        .collect()
}

/// The keys with the toggle bits (`NumLock`, `ScrollLock`, `CapsLock`) cleared from
/// `control`: they follow the machine running the tests.
fn without_toggles(keys: &[KeyInput]) -> Vec<KeyInput> {
    keys.iter()
        .map(|k| KeyInput {
            control: k.control & !TOGGLE_BITS,
            ..*k
        })
        .collect()
}

#[test]
fn posted_char_becomes_text() {
    let events = record(|w| post(w.hwnd(), WM_CHAR, 0xF1, 1));
    assert_eq!(events, [WindowEvent::Text('ñ')]);
}

#[test]
fn surrogate_pair_becomes_one_char() {
    let events = record(|w| {
        post(w.hwnd(), WM_CHAR, 0xD83D, 1);
        post(w.hwnd(), WM_CHAR, 0xDE00, 1);
    });
    assert_eq!(events, [WindowEvent::Text('😀')]);
}

#[test]
fn lone_surrogates_are_dropped() {
    let events = record(|w| {
        post(w.hwnd(), WM_CHAR, 0xDE00, 1); // low without high
        post(w.hwnd(), WM_CHAR, 0xD83D, 1); // high followed by a non-surrogate
        post(w.hwnd(), WM_CHAR, usize::from(b'a'), 1);
    });
    assert_eq!(events, [WindowEvent::Text('a')]);
}

#[test]
fn syschar_becomes_text() {
    let events = record(|w| post(w.hwnd(), WM_SYSCHAR, usize::from(b'x'), 1 | ALT_CONTEXT));
    assert_eq!(events, [WindowEvent::Text('x')]);
}

#[test]
fn keydown_reports_vk_scan_and_mods() {
    let events = record(|w| post(w.hwnd(), WM_KEYDOWN, usize::from(VK_LEFT), 1 | (0x4B << 16)));
    assert_eq!(
        without_toggles(&keys(&events)),
        [KeyInput {
            vk: 0x25,
            scan: 0x4B,
            mods: KeyMods::default(),
            repeat: false,
            base_char: None,
            extended: false,
            control: 0,
            unicode: None,
        }]
    );
}

#[test]
fn keydown_reports_repeat_and_base_char() {
    // 'A' (scan 0x1E) gives 'a' with no modifiers on every Latin layout.
    let events = record(|w| {
        post(
            w.hwnd(),
            WM_KEYDOWN,
            0x41,
            1 | (0x1E << 16) | PREVIOUS_STATE,
        );
    });
    let keys = keys(&events);
    assert_eq!(keys.len(), 1);
    // CapsLock may be on where the tests run.
    assert!(matches!(keys[0].unicode, Some('a' | 'A')));
    assert_eq!(
        without_toggles(&keys),
        [KeyInput {
            vk: 0x41,
            scan: 0x1E,
            mods: KeyMods::default(),
            repeat: true,
            base_char: Some('a'),
            extended: false,
            control: 0,
            unicode: keys[0].unicode,
        }]
    );
}

#[test]
fn syskeydown_reports_alt() {
    let events = record(|w| {
        post(
            w.hwnd(),
            WM_SYSKEYDOWN,
            0x58,
            1 | (0x2D << 16) | ALT_CONTEXT,
        );
    });
    let keys = keys(&events);
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].vk, 0x58);
    assert_eq!(
        keys[0].mods,
        KeyMods {
            alt: true,
            ..KeyMods::default()
        }
    );
    assert_eq!(keys[0].base_char, Some('x'));
    assert_eq!(
        keys[0].control & !TOGGLE_BITS,
        0x02,
        "the Alt context reads as LEFT_ALT_PRESSED"
    );
}

#[test]
fn alt_f4_still_closes() {
    // DefWindowProcW turns Alt+F4 into WM_SYSCOMMAND/SC_CLOSE and then WM_CLOSE, possibly
    // through the queue, so this app waits for CloseRequested itself instead of a sentinel.
    #[derive(Default)]
    struct UntilClose {
        events: Vec<WindowEvent>,
        closed: bool,
        timed_out: bool,
    }
    impl App for UntilClose {
        fn event(&mut self, _window: &Window, event: WindowEvent) -> Control {
            match event {
                WindowEvent::CloseRequested => {
                    self.closed = true;
                    Control::Exit
                }
                WindowEvent::Marker(TIMEOUT) => {
                    self.timed_out = true;
                    Control::Exit
                }
                e => {
                    self.events.push(e);
                    Control::Idle
                }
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
    post(
        hwnd,
        WM_SYSKEYDOWN,
        usize::from(VK_F4),
        1 | (0x3E << 16) | ALT_CONTEXT,
    );
    let mut app = UntilClose::default();
    run(&window, &mut app).unwrap();
    drop(watchdog);
    assert!(!app.timed_out, "no CloseRequested; got {:?}", app.events);
    assert!(app.closed);
    assert!(
        keys(&app.events).is_empty(),
        "Alt+F4 is not reported as a key"
    );
}

#[test]
fn wakes_from_another_thread_coalesce() {
    let events = record(|w| {
        let waker = w.waker();
        thread::spawn(move || {
            for _ in 0..100 {
                waker.wake();
            }
        })
        .join()
        .unwrap();
    });
    let wakes = events.iter().filter(|e| **e == WindowEvent::Wake).count();
    assert!((1..=2).contains(&wakes), "got {wakes} wakes");
    assert_eq!(wakes, events.len(), "only wakes expected: {events:?}");
}

#[test]
fn wake_after_delivery_is_delivered_again() {
    struct TwoWakes {
        wakes: u32,
        timed_out: bool,
    }
    impl App for TwoWakes {
        fn event(&mut self, window: &Window, event: WindowEvent) -> Control {
            match event {
                WindowEvent::Wake => {
                    self.wakes += 1;
                    if self.wakes == 1 {
                        window.waker().wake();
                        Control::Idle
                    } else {
                        Control::Exit
                    }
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
    let watchdog = Watchdog::new(window.hwnd());
    window.waker().wake();
    let mut app = TwoWakes {
        wakes: 0,
        timed_out: false,
    };
    run(&window, &mut app).unwrap();
    drop(watchdog);
    assert!(!app.timed_out);
    assert_eq!(app.wakes, 2);
}

#[test]
fn waker_is_a_no_op_after_the_window_is_gone() {
    let window = hidden_window();
    let waker = window.waker();
    drop(window);
    waker.wake();
    thread::spawn(move || waker.wake()).join().unwrap();
}

#[test]
fn marker_carries_wparam() {
    let events = record(|w| post_marker(w.hwnd(), 42));
    assert_eq!(events, [WindowEvent::Marker(42)]);
}

fn test_command_message() -> u32 {
    // SAFETY: the argument is a valid NUL-terminated wide string literal.
    let id = unsafe { RegisterWindowMessageW(w!("DolfTerm.TestCommand")) };
    assert_ne!(id, 0);
    id
}

#[test]
fn test_command_is_reported_only_when_asked_for_in_debug_builds() {
    // Without `test_commands` the message is unknown to the window, in every build.
    let events = record(|w| post(w.hwnd(), test_command_message(), 3, 0));
    assert_eq!(events, []);
    let window = Window::create(&WindowOptions {
        test_commands: true,
        ..hidden_options()
    })
    .expect("create window");
    let events = record_in(window, |w| post(w.hwnd(), test_command_message(), 3, 0));
    if cfg!(debug_assertions) {
        assert_eq!(events, [WindowEvent::TestCommand(3)]);
    } else {
        assert_eq!(events, [], "release builds never register the test command");
    }
}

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

fn send_copydata_same_thread(hwnd: isize, payload: &[u8]) {
    assert_owned(hwnd);
    let data = COPYDATASTRUCT {
        dwData: 7,
        cbData: u32::try_from(payload.len()).unwrap(),
        lpData: payload.as_ptr() as *mut _,
    };
    // SAFETY: the window belongs to this thread, so the window procedure runs synchronously
    // and lParam points to a COPYDATASTRUCT that outlives the call.
    let handled = unsafe {
        SendMessageW(
            HWND(hwnd as *mut _),
            WM_COPYDATA,
            Some(WPARAM(0)),
            Some(LPARAM(std::ptr::from_ref(&data) as isize)),
        )
    };
    assert_eq!(handled.0, 0, "WM_COPYDATA must not be handled");
}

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

fn thread_cpu() -> Duration {
    let (mut c, mut e, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: the pseudo handle of the current thread and four valid out pointers.
    unsafe {
        GetThreadTimes(
            GetCurrentThread(),
            &raw mut c,
            &raw mut e,
            &raw mut k,
            &raw mut u,
        )
    }
    .unwrap();
    let ticks = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    Duration::from_nanos((ticks(k) + ticks(u)) * 100)
}

#[test]
fn idle_loop_does_not_spin() {
    struct Idle {
        frames: u32,
        cpu_at_wake: Option<Duration>,
        timed_out: bool,
    }
    impl App for Idle {
        fn event(&mut self, _window: &Window, event: WindowEvent) -> Control {
            match event {
                WindowEvent::Wake => {
                    self.cpu_at_wake = Some(thread_cpu());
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
            self.frames += 1;
            Control::Idle
        }
        fn frame_waitable(&self) -> Option<isize> {
            None
        }
    }
    let window = hidden_window();
    let watchdog = Watchdog::new(window.hwnd());
    let waker = window.waker();
    let waking = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        waker.wake();
    });
    let mut app = Idle {
        frames: 0,
        cpu_at_wake: None,
        timed_out: false,
    };
    let start = Instant::now();
    let cpu_before = thread_cpu();
    run(&window, &mut app).unwrap();
    let elapsed = start.elapsed();
    drop(watchdog);
    waking.join().unwrap();
    assert!(!app.timed_out);
    assert!(
        elapsed >= Duration::from_millis(290),
        "woke early: {elapsed:?}"
    );
    assert_eq!(app.frames, 0);
    let cpu = app.cpu_at_wake.unwrap().saturating_sub(cpu_before);
    assert!(cpu < Duration::from_millis(20), "idle loop used {cpu:?}");
}

#[test]
fn redraw_without_waitable_calls_frame() {
    struct OneFrame {
        frames: u32,
        timed_out: bool,
    }
    impl App for OneFrame {
        fn event(&mut self, _window: &Window, event: WindowEvent) -> Control {
            match event {
                WindowEvent::Marker(SENTINEL) => Control::Redraw,
                WindowEvent::Marker(TIMEOUT) => {
                    self.timed_out = true;
                    Control::Exit
                }
                _ => Control::Idle,
            }
        }
        fn frame(&mut self, _window: &Window) -> Control {
            self.frames += 1;
            Control::Exit
        }
        fn frame_waitable(&self) -> Option<isize> {
            None
        }
    }
    let window = hidden_window();
    let watchdog = Watchdog::new(window.hwnd());
    post_marker(window.hwnd(), SENTINEL);
    let mut app = OneFrame {
        frames: 0,
        timed_out: false,
    };
    run(&window, &mut app).unwrap();
    drop(watchdog);
    assert!(!app.timed_out);
    assert_eq!(app.frames, 1);
}

#[test]
fn redraw_waits_for_the_waitable() {
    struct Waits {
        waitable: isize,
        redraw_at: Option<Instant>,
        frame_at: Option<Instant>,
        frames: u32,
        events_while_waiting: u32,
        timed_out: bool,
    }
    impl App for Waits {
        fn event(&mut self, _window: &Window, event: WindowEvent) -> Control {
            match event {
                WindowEvent::Marker(SENTINEL) => {
                    self.redraw_at = Some(Instant::now());
                    Control::Redraw
                }
                WindowEvent::Marker(2) => {
                    // Input still flows while a frame is pending on the waitable.
                    self.events_while_waiting += 1;
                    Control::Idle
                }
                WindowEvent::Marker(TIMEOUT) => {
                    self.timed_out = true;
                    Control::Exit
                }
                _ => Control::Idle,
            }
        }
        fn frame(&mut self, _window: &Window) -> Control {
            self.frames += 1;
            self.frame_at = Some(Instant::now());
            Control::Exit
        }
        fn frame_waitable(&self) -> Option<isize> {
            Some(self.waitable)
        }
    }
    // SAFETY: creates an unnamed auto-reset event, initially non-signalled.
    let event = unsafe { CreateEventW(None, false, false, None) }.unwrap();
    let window = hidden_window();
    let hwnd = window.hwnd();
    let watchdog = Watchdog::new(hwnd);
    post_marker(hwnd, SENTINEL);
    let raw = event.0 as isize;
    let signaller = thread::spawn(move || {
        thread::sleep(Duration::from_millis(100));
        post_marker(hwnd, 2);
        thread::sleep(Duration::from_millis(100));
        // SAFETY: the event handle stays open until after this thread is joined.
        unsafe { SetEvent(HANDLE(raw as *mut _)) }.unwrap();
    });
    let mut app = Waits {
        waitable: raw,
        redraw_at: None,
        frame_at: None,
        frames: 0,
        events_while_waiting: 0,
        timed_out: false,
    };
    run(&window, &mut app).unwrap();
    drop(watchdog);
    signaller.join().unwrap();
    // SAFETY: the handle was created above and is no longer used.
    unsafe { windows::Win32::Foundation::CloseHandle(event) }.unwrap();
    assert!(!app.timed_out);
    assert_eq!(app.frames, 1);
    assert_eq!(app.events_while_waiting, 1);
    let waited = app.frame_at.unwrap() - app.redraw_at.unwrap();
    assert!(
        waited >= Duration::from_millis(150),
        "frame before the waitable: {waited:?}"
    );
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
fn invalid_options_are_rejected() {
    let zero = WindowOptions {
        title: String::new(),
        client_dip: (0, 300),
        visible: false,
        custom_frame: false,
        icon_resource: None,
        test_commands: false,
    };
    assert!(Window::create(&zero).is_err());
    let nul = WindowOptions {
        title: "a\0b".into(),
        client_dip: (400, 300),
        visible: false,
        custom_frame: false,
        icon_resource: None,
        test_commands: false,
    };
    assert!(Window::create(&nul).is_err());
}

fn window_text(hwnd: isize) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: a window of this thread; the buffer and its length match.
    let n = unsafe { GetWindowTextW(HWND(hwnd as *mut _), &mut buf) };
    String::from_utf16_lossy(&buf[..usize::try_from(n).unwrap()])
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

/// Exits on the first event that `done` accepts (or on the timeout marker) and records the rest.
struct Until {
    done: fn(&WindowEvent) -> bool,
    events: Vec<WindowEvent>,
    finished: bool,
    timed_out: bool,
}

impl Until {
    fn new(done: fn(&WindowEvent) -> bool) -> Self {
        Self {
            done,
            events: Vec::new(),
            finished: false,
            timed_out: false,
        }
    }
}

impl App for Until {
    fn event(&mut self, _window: &Window, event: WindowEvent) -> Control {
        if event == WindowEvent::Marker(TIMEOUT) {
            self.timed_out = true;
            return Control::Exit;
        }
        if (self.done)(&event) {
            self.finished = true;
            return Control::Exit;
        }
        self.events.push(event);
        Control::Idle
    }
    fn frame(&mut self, _window: &Window) -> Control {
        Control::Idle
    }
    fn frame_waitable(&self) -> Option<isize> {
        None
    }
}

fn send_from_other_thread(hwnd: isize, msg: u32, wparam: usize) {
    assert_owned(hwnd);
    let mut result = 0;
    // SAFETY: the window belongs to this process; the message carries no pointers.
    let sent = unsafe {
        SendMessageTimeoutW(
            HWND(hwnd as *mut _),
            msg,
            WPARAM(wparam),
            LPARAM(0),
            SMTO_BLOCK,
            3000,
            Some(&raw mut result),
        )
    };
    assert_ne!(sent.0, 0, "the window did not process message 0x{msg:x}");
}

#[test]
fn sent_message_reaches_the_idle_loop() {
    // Nothing is posted: only a cross-thread SendMessage, which the loop must not leave queued.
    for _ in 0..20 {
        let window = hidden_window();
        let hwnd = window.hwnd();
        let watchdog = Watchdog::new(hwnd);
        let marker = marker_message();
        let sender = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            let sent_at = Instant::now();
            send_from_other_thread(hwnd, marker, 42);
            sent_at
        });
        let mut app = Until::new(|e| *e == WindowEvent::Marker(42));
        run(&window, &mut app).unwrap();
        let seen_at = Instant::now();
        drop(watchdog);
        let sent_at = sender.join().unwrap();
        assert!(!app.timed_out, "the sent marker never reached the app");
        assert!(app.finished);
        let latency = seen_at.saturating_duration_since(sent_at);
        assert!(latency < Duration::from_millis(500), "took {latency:?}");
    }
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

#[test]
fn alt_f4_auto_repeat_does_not_close() {
    let events = record(|w| {
        post(
            w.hwnd(),
            WM_SYSKEYDOWN,
            usize::from(VK_F4),
            1 | (0x3E << 16) | ALT_CONTEXT | PREVIOUS_STATE,
        );
    });
    assert_eq!(events, []);
}

#[test]
fn alt_f4_respects_a_disabled_close_item() {
    let events = record(|w| {
        let hwnd = HWND(w.hwnd() as *mut _);
        // SAFETY: a window of this thread; the system menu belongs to it.
        unsafe {
            let menu = GetSystemMenu(hwnd, false);
            let _ = EnableMenuItem(menu, SC_CLOSE, MF_BYCOMMAND | MF_GRAYED);
        }
        post(
            w.hwnd(),
            WM_SYSKEYDOWN,
            usize::from(VK_F4),
            1 | (0x3E << 16) | ALT_CONTEXT,
        );
    });
    assert_eq!(events, []);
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

/// `MK_*` flags of a mouse message's wParam (winuser.h).
const MK_LBUTTON: usize = 0x0001;
const MK_RBUTTON: usize = 0x0002;
const MK_SHIFT: usize = 0x0004;
/// `HTCLIENT` hit-test code.
const HTCLIENT: isize = 1;

const SHIFT: KeyMods = KeyMods {
    shift: true,
    ctrl: false,
    alt: false,
    alt_gr: false,
};

/// A mouse message's lParam: signed 16-bit x and y (`MAKELPARAM`).
fn point_lparam(x: i32, y: i32) -> isize {
    let word = |v: i32| usize::from(i16::try_from(v).unwrap().cast_unsigned());
    ((word(y) << 16) | word(x)).cast_signed()
}

/// The button, wheel and cancel events (pointer moves dropped: the system may synthesise some).
fn presses(events: &[WindowEvent]) -> Vec<WindowEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                WindowEvent::MouseDown { .. }
                    | WindowEvent::MouseUp { .. }
                    | WindowEvent::Wheel { .. }
                    | WindowEvent::MouseCancel
            )
        })
        .cloned()
        .collect()
}

#[test]
fn mouse_messages_become_events() {
    let events = record(|w| {
        post(
            w.hwnd(),
            WM_LBUTTONDOWN,
            MK_LBUTTON | MK_SHIFT,
            point_lparam(10, 20),
        );
        post(w.hwnd(), WM_LBUTTONUP, MK_SHIFT, point_lparam(10, 20));
    });
    assert_eq!(
        presses(&events),
        [
            WindowEvent::MouseDown {
                button: MouseButton::Left,
                x: 10,
                y: 20,
                mods: SHIFT,
                clicks: 1,
            },
            WindowEvent::MouseUp {
                button: MouseButton::Left,
                x: 10,
                y: 20,
                mods: SHIFT,
            },
        ]
    );
}

#[test]
fn mouse_moves_report_signed_coordinates_and_held_buttons() {
    let events = record(|w| {
        post(w.hwnd(), WM_LBUTTONDOWN, MK_LBUTTON, point_lparam(10, 20));
        post(w.hwnd(), WM_MOUSEMOVE, MK_LBUTTON, point_lparam(-3, -4));
        post(w.hwnd(), WM_LBUTTONUP, 0, point_lparam(-3, -4));
        // Never pressed in this window: no release is reported.
        post(w.hwnd(), WM_RBUTTONUP, 0, point_lparam(1, 1));
    });
    assert!(events.contains(&WindowEvent::MouseMove {
        x: -3,
        y: -4,
        mods: KeyMods::default(),
        buttons: MouseButtons {
            left: true,
            middle: false,
            right: false,
        },
    }));
    assert_eq!(
        presses(&events).last(),
        Some(&WindowEvent::MouseUp {
            button: MouseButton::Left,
            x: -3,
            y: -4,
            mods: KeyMods::default(),
        })
    );
}

#[test]
fn repeated_down_counts_clicks() {
    let events = record(|w| {
        for _ in 0..3 {
            post(w.hwnd(), WM_LBUTTONDOWN, MK_LBUTTON, point_lparam(30, 40));
            post(w.hwnd(), WM_LBUTTONUP, 0, point_lparam(30, 40));
        }
    });
    let clicks: Vec<u8> = events
        .iter()
        .filter_map(|e| match e {
            WindowEvent::MouseDown { clicks, .. } => Some(*clicks),
            _ => None,
        })
        .collect();
    assert_eq!(clicks, [1, 2, 3]);
}

#[test]
fn capture_or_focus_loss_cancels_the_press() {
    let events = record(|w| {
        post(w.hwnd(), WM_LBUTTONDOWN, MK_LBUTTON, point_lparam(1, 2));
        post(w.hwnd(), WM_CAPTURECHANGED, 0, 0);
        // The press was cancelled: its release is not reported.
        post(w.hwnd(), WM_LBUTTONUP, 0, point_lparam(1, 2));
        post(w.hwnd(), WM_RBUTTONDOWN, MK_RBUTTON, point_lparam(1, 2));
        post(w.hwnd(), WM_KILLFOCUS, 0, 0);
        // Nothing is held any more: no second cancel.
        post(w.hwnd(), WM_CAPTURECHANGED, 0, 0);
    });
    let kinds: Vec<&str> = events
        .iter()
        .filter_map(|e| match e {
            WindowEvent::MouseDown { .. } => Some("down"),
            WindowEvent::MouseUp { .. } => Some("up"),
            WindowEvent::MouseCancel => Some("cancel"),
            WindowEvent::Focus(false) => Some("blur"),
            _ => None,
        })
        .collect();
    assert_eq!(kinds, ["down", "cancel", "down", "cancel", "blur"]);
}

#[test]
fn wheel_coordinates_are_client_relative() {
    let events = record(|w| {
        let mut origin = POINT { x: 0, y: 0 };
        // SAFETY: a window of this thread and a valid in/out pointer.
        assert!(unsafe { ClientToScreen(HWND(w.hwnd() as *mut _), &raw mut origin) }.as_bool());
        post(
            w.hwnd(),
            WM_MOUSEWHEEL,
            120 << 16,
            point_lparam(origin.x + 5, origin.y + 7),
        );
    });
    assert_eq!(
        presses(&events),
        [WindowEvent::Wheel {
            x: 5,
            y: 7,
            mods: KeyMods::default(),
            delta: 120,
        }]
    );
}

#[test]
fn ibeam_cursor_over_client() {
    let window = hidden_window();
    let hwnd = window.hwnd();
    assert_owned(hwnd);
    // SAFETY: a window of this thread, sent synchronously; no pointers.
    let r = unsafe {
        SendMessageW(
            HWND(hwnd as *mut _),
            WM_SETCURSOR,
            Some(WPARAM(hwnd.cast_unsigned())),
            Some(LPARAM(
                HTCLIENT | (isize::try_from(WM_MOUSEMOVE).unwrap() << 16),
            )),
        )
    };
    assert_eq!(r.0, 1, "WM_SETCURSOR over the client area is handled");
}

#[test]
fn class_has_no_double_click_style() {
    let window = hidden_window();
    // SAFETY: plain query on a window of this thread.
    let style = unsafe { GetClassLongPtrW(HWND(window.hwnd() as *mut _), GCL_STYLE) };
    assert_eq!(style & CS_DBLCLKS.0 as usize, 0);
}

/// Bit 24 of a key message's lParam: an extended key (right-hand Ctrl/Alt, arrows, keypad Enter).
const EXTENDED: isize = 1 << 24;
/// Bits 30 and 31 of a key-up lParam: the key was down and is being released.
const KEY_UP_BITS: isize = (1 << 30) | (1 << 31);
/// `dwControlKeyState` bits that come from the keyboard toggles (`NumLock`, `ScrollLock`,
/// `CapsLock`), whose state depends on the machine running the tests.
const TOGGLE_BITS: u32 = 0x20 | 0x40 | 0x80;
const ENHANCED_KEY: u32 = 0x100;
const WM_KEYUP: u32 = 0x0101;
const WM_SYSKEYUP: u32 = 0x0105;
const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
const WM_IME_COMPOSITION: u32 = 0x010F;
const GCS_COMPSTR: isize = 0x0008;
const GCS_RESULTSTR: isize = 0x0800;

fn key_ups(events: &[WindowEvent]) -> Vec<KeyInput> {
    events
        .iter()
        .filter_map(|e| match e {
            WindowEvent::KeyUp(k) => Some(*k),
            _ => None,
        })
        .collect()
}

/// Sends `msg` to `hwnd` from its own thread and returns the window procedure's result.
fn send(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize {
    assert_owned(hwnd);
    // SAFETY: the window belongs to this process and thread; no pointers are passed.
    unsafe {
        SendMessageW(
            HWND(hwnd as *mut _),
            msg,
            Some(WPARAM(wparam)),
            Some(LPARAM(lparam)),
        )
    }
    .0
}

#[test]
fn key_up_is_delivered() {
    let events = record(|w| {
        post(w.hwnd(), WM_KEYUP, 0x41, 1 | (0x1E << 16) | KEY_UP_BITS);
        post(
            w.hwnd(),
            WM_SYSKEYUP,
            0x58,
            1 | (0x2D << 16) | ALT_CONTEXT | KEY_UP_BITS,
        );
        // The release of Alt itself (VK_MENU).
        post(
            w.hwnd(),
            WM_SYSKEYUP,
            0x12,
            1 | (0x38 << 16) | ALT_CONTEXT | KEY_UP_BITS,
        );
    });
    let ups = key_ups(&events);
    assert_eq!(ups.len(), 3, "{events:?}");
    assert_eq!((ups[0].vk, ups[0].scan), (0x41, 0x1E));
    assert!(!ups[0].repeat, "a key-up is never a repeat");
    assert!(!ups[0].extended);
    assert_eq!(ups[1].vk, 0x58);
    assert!(ups[1].mods.alt);
    assert_eq!(
        ups[1].control & !TOGGLE_BITS,
        0x02,
        "Left Alt from the context code"
    );
    assert_eq!(ups[2].vk, 0x12);
    assert_eq!(
        ups[2].control & !TOGGLE_BITS,
        0,
        "Alt is no longer down once it is released"
    );
    assert!(keys(&events).is_empty(), "no key-down for a release");
}

#[test]
fn extended_bit_is_exposed() {
    const VK_RETURN: usize = 0x0D;
    let events = record(|w| {
        post(w.hwnd(), WM_KEYDOWN, VK_RETURN, 1 | (0x1C << 16) | EXTENDED);
        post(w.hwnd(), WM_KEYDOWN, VK_RETURN, 1 | (0x1C << 16));
    });
    let keys = keys(&events);
    assert_eq!(keys.len(), 2);
    assert!(keys[0].extended);
    assert_eq!(keys[0].control & ENHANCED_KEY, ENHANCED_KEY);
    assert_eq!(
        keys[0].scan, 0x1C,
        "the extended flag is not part of the scan code"
    );
    assert!(!keys[1].extended);
    assert_eq!(keys[1].control & ENHANCED_KEY, 0);
    assert_eq!(keys[1].control & !TOGGLE_BITS, 0, "no modifier is held");
    assert_eq!(
        keys[1].unicode,
        Some('\r'),
        "Enter produces a carriage return"
    );
}

#[test]
fn keydown_reports_the_unicode_char() {
    let events = record(|w| post(w.hwnd(), WM_KEYDOWN, 0x41, 1 | (0x1E << 16)));
    let keys = keys(&events);
    assert_eq!(keys.len(), 1);
    // CapsLock may be on where the tests run.
    assert!(matches!(keys[0].unicode, Some('a' | 'A')), "{:?}", keys[0]);
}

#[test]
fn ime_start_composition_is_consumed() {
    let mut result = None;
    let events = record(|w| result = Some(send(w.hwnd(), WM_IME_STARTCOMPOSITION, 0, 0)));
    assert_eq!(result, Some(0));
    assert!(events.is_empty(), "{events:?}");
}

#[test]
fn ime_end_composition_is_reported() {
    let mut result = None;
    let events = record(|w| result = Some(send(w.hwnd(), WM_IME_ENDCOMPOSITION, 0, 0)));
    assert_eq!(result, Some(0));
    assert_eq!(events, [WindowEvent::ImeEnd]);
}

#[test]
fn spoofed_ime_composition_reads_only_the_own_context() {
    // No IME is composing in this thread's context, so a spoofed WM_IME_COMPOSITION finds no
    // result string: nothing is committed, and no WM_IME_CHAR/WM_CHAR is synthesised.
    let mut results = Vec::new();
    let events = record(|w| {
        results.push(send(w.hwnd(), WM_IME_COMPOSITION, 0x41, GCS_RESULTSTR));
        results.push(send(
            w.hwnd(),
            WM_IME_COMPOSITION,
            0x41,
            GCS_COMPSTR | GCS_RESULTSTR,
        ));
    });
    assert_eq!(results, [0, 0]);
    assert!(
        events.iter().all(
            |e| matches!(e, WindowEvent::ImeComposition { text, cursor: 0 } if text.is_empty())
        ),
        "{events:?}"
    );
}

#[test]
fn set_ime_area_does_not_fail_without_ime() {
    let window = hidden_window();
    window.set_ime_area(10, 20, 16);
    window.set_ime_area(-5, i32::MAX, i32::MAX);
    window.set_ime_area(0, 0, -1);
    window.close();
    window.set_ime_area(1, 1, 1);
}

// --- Custom title bar (milestone 3.3a, S16) -------------------------------------------------

const WM_NCCALCSIZE: u32 = 0x0083;
const WM_NCHITTEST: u32 = 0x0084;
const WM_NCMOUSEMOVE: u32 = 0x00A0;
const WM_NCLBUTTONDOWN: u32 = 0x00A1;
const WM_NCLBUTTONUP: u32 = 0x00A2;
const WM_NCMOUSELEAVE: u32 = 0x02A2;
const WM_GETMINMAXINFO: u32 = 0x0024;
const WM_GETICON: u32 = 0x007F;
const HTCAPTION: usize = 2;
const HTLEFT: isize = 10;
const HTTOP: isize = 12;
const HTMINBUTTON: usize = 8;
const HTMAXBUTTON: usize = 9;
const HTCLOSE: usize = 20;
const SIZE_MAXIMIZED: usize = 2;
const ICON_SMALL: usize = 0;
const ICON_BIG: usize = 1;
/// Client size of the custom-frame test windows, in DIP (above the 640 x 400 minimum).
const CHROME_DIP: (u32, u32) = (800, 500);

fn chrome_options() -> WindowOptions {
    WindowOptions {
        title: "dolf-window chrome test".into(),
        client_dip: CHROME_DIP,
        visible: false,
        custom_frame: true,
        icon_resource: None,
        test_commands: false,
    }
}

fn chrome_window() -> Window {
    Window::create(&chrome_options()).expect("create window")
}

fn px(dip: u32, dpi: u32) -> i32 {
    i32::try_from((dip * dpi + 48) / 96).unwrap()
}

/// The resize frame thickness at `dpi`, as the window computes it.
fn frame_px(dpi: u32) -> i32 {
    // SAFETY: plain queries.
    unsafe {
        GetSystemMetricsForDpi(SM_CXFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// Title-bar regions for a client area `w` pixels wide: 40 px high, one tab at x 100..300 and
/// the three 46 px buttons at the right end, with the terminal below.
fn test_regions(w: i32) -> ChromeRegions {
    let button = |i: i32| RectPx {
        x: w - 46 * (3 - i),
        y: 0,
        w: 46,
        h: 40,
    };
    ChromeRegions {
        caption_h: 40,
        minimize: button(0),
        maximize: button(1),
        close: button(2),
        interactive: vec![RectPx {
            x: 100,
            y: 0,
            w: 200,
            h: 40,
        }],
        text_area: Some(RectPx {
            x: 0,
            y: 40,
            w,
            h: 400,
        }),
        ..ChromeRegions::default()
    }
}

fn center(r: RectPx) -> (i32, i32) {
    (r.x + r.w / 2, r.y + r.h / 2)
}

/// `WM_NCHITTEST` at the client point `p`, sent with screen coordinates as the system does.
fn nc_hit(window: &Window, p: (i32, i32)) -> isize {
    let mut point = POINT { x: p.0, y: p.1 };
    // SAFETY: a window of this thread and a valid in/out pointer.
    assert!(unsafe { ClientToScreen(HWND(window.hwnd() as *mut _), &raw mut point) }.as_bool());
    send(
        window.hwnd(),
        WM_NCHITTEST,
        0,
        point_lparam(point.x, point.y),
    )
}

/// The client rectangle `WM_NCCALCSIZE` makes of the window rectangle `proposed`.
fn nc_calc(window: &Window, proposed: RECT) -> RECT {
    let mut params = NCCALCSIZE_PARAMS {
        rgrc: [proposed; 3],
        lppos: std::ptr::null_mut(),
    };
    assert_owned(window.hwnd());
    // SAFETY: a window of this thread, sent synchronously; lParam points to a live
    // NCCALCSIZE_PARAMS for the whole call.
    let r = unsafe {
        SendMessageW(
            HWND(window.hwnd() as *mut _),
            WM_NCCALCSIZE,
            Some(WPARAM(1)),
            Some(LPARAM(std::ptr::from_mut(&mut params) as isize)),
        )
    };
    assert_eq!(r.0, 0, "the proposed rectangle becomes the client area");
    params.rgrc[0]
}

/// The `ptMinTrackSize` the window reports.
fn min_track(window: &Window) -> (i32, i32) {
    let mut info = MINMAXINFO::default();
    assert_owned(window.hwnd());
    // SAFETY: a window of this thread, sent synchronously; lParam points to a live MINMAXINFO.
    unsafe {
        SendMessageW(
            HWND(window.hwnd() as *mut _),
            WM_GETMINMAXINFO,
            Some(WPARAM(0)),
            Some(LPARAM(std::ptr::from_mut(&mut info) as isize)),
        );
    }
    (info.ptMinTrackSize.x, info.ptMinTrackSize.y)
}

fn caption_events(events: &[WindowEvent]) -> Vec<WindowEvent> {
    events
        .iter()
        .filter(|e| {
            matches!(
                e,
                WindowEvent::CaptionHover(_)
                    | WindowEvent::CaptionPressed(_)
                    | WindowEvent::CloseRequested
                    | WindowEvent::Minimized
                    | WindowEvent::Maximized(_)
            )
        })
        .cloned()
        .collect()
}

#[test]
fn custom_frame_client_is_the_requested_size() {
    let window = chrome_window();
    let dpi = window.dpi();
    assert_eq!(
        window.client_size_px(),
        (
            u32::try_from(px(CHROME_DIP.0, dpi)).unwrap(),
            u32::try_from(px(CHROME_DIP.1, dpi)).unwrap()
        )
    );
    assert!(!window.is_maximized());
}

#[test]
fn nccalcsize_keeps_the_top_edge_while_restored() {
    let window = chrome_window();
    let f = frame_px(window.dpi());
    let proposed = RECT {
        left: 100,
        top: 50,
        right: 1100,
        bottom: 850,
    };
    assert_eq!(
        nc_calc(&window, proposed),
        RECT {
            left: 100 + f,
            top: 50,
            right: 1100 - f,
            bottom: 850 - f,
        }
    );
}

#[test]
fn nchittest_uses_the_regions() {
    let window = chrome_window();
    let (w, _) = window.client_size_px();
    let w = i32::try_from(w).unwrap();
    let regions = test_regions(w);
    window.set_chrome_regions(regions.clone());
    let f = frame_px(window.dpi());
    assert_eq!(
        nc_hit(&window, center(regions.maximize)),
        HTMAXBUTTON.cast_signed()
    );
    assert_eq!(
        nc_hit(&window, center(regions.minimize)),
        HTMINBUTTON.cast_signed()
    );
    assert_eq!(
        nc_hit(&window, center(regions.close)),
        HTCLOSE.cast_signed()
    );
    assert_eq!(nc_hit(&window, (150, 20)), HTCLIENT, "a tab is client");
    assert_eq!(
        nc_hit(&window, (500, 20)),
        HTCAPTION.cast_signed(),
        "free title bar drags"
    );
    assert_eq!(nc_hit(&window, (500, 200)), HTCLIENT, "the terminal");
    assert_eq!(nc_hit(&window, (500, f / 2)), HTTOP, "top resize edge");
    // Left of the client area is the system's resize frame.
    assert_eq!(nc_hit(&window, (-f / 2, 200)), HTLEFT);

    // Without the custom frame the same point is the plain client area.
    let plain = hidden_window();
    plain.set_chrome_regions(regions.clone());
    assert_eq!(nc_hit(&plain, (300, 20)), HTCLIENT);
}

#[test]
fn caption_minimize_click_minimizes() {
    let mut iconic = false;
    let events = record_in(chrome_window(), |w| {
        send(w.hwnd(), WM_NCLBUTTONDOWN, HTMINBUTTON, 0);
        send(w.hwnd(), WM_NCLBUTTONUP, HTMINBUTTON, 0);
        // SAFETY: plain query on a window of this thread.
        iconic = unsafe { IsIconic(HWND(w.hwnd() as *mut _)) }.as_bool();
    });
    assert!(iconic, "the window is minimized");
    assert_eq!(
        caption_events(&events),
        [
            WindowEvent::CaptionPressed(Some(CaptionButton::Minimize)),
            WindowEvent::Minimized,
            WindowEvent::CaptionPressed(None),
        ]
    );
}

#[test]
fn forged_caption_button_up_without_down_is_ignored() {
    let events = record_in(chrome_window(), |w| {
        // A release with no press at all.
        post(w.hwnd(), WM_NCLBUTTONUP, HTCLOSE, 0);
        // A press on another button released over Close.
        post(w.hwnd(), WM_NCLBUTTONDOWN, HTMINBUTTON, 0);
        post(w.hwnd(), WM_NCLBUTTONUP, HTCLOSE, 0);
        // A press on Close that left the non-client area before its release.
        post(w.hwnd(), WM_NCLBUTTONDOWN, HTCLOSE, 0);
        post(w.hwnd(), WM_NCMOUSELEAVE, 0, 0);
        post(w.hwnd(), WM_NCLBUTTONUP, HTCLOSE, 0);
    });
    assert!(!events.contains(&WindowEvent::CloseRequested), "{events:?}");
    assert!(!events.contains(&WindowEvent::Minimized), "{events:?}");
}

#[test]
fn caption_close_click_requests_close() {
    let events = record_in(chrome_window(), |w| {
        post(w.hwnd(), WM_NCLBUTTONDOWN, HTCLOSE, 0);
        post(w.hwnd(), WM_NCLBUTTONUP, HTCLOSE, 0);
    });
    assert_eq!(
        caption_events(&events),
        [
            WindowEvent::CaptionPressed(Some(CaptionButton::Close)),
            WindowEvent::CloseRequested,
            WindowEvent::CaptionPressed(None),
        ]
    );
}

#[test]
fn caption_hover_events_only_on_change() {
    let events = record_in(chrome_window(), |w| {
        post(w.hwnd(), WM_NCMOUSEMOVE, HTMAXBUTTON, 0);
        post(w.hwnd(), WM_NCMOUSEMOVE, HTMAXBUTTON, 0);
        post(w.hwnd(), WM_NCMOUSEMOVE, HTCLOSE, 0);
        post(w.hwnd(), WM_NCMOUSEMOVE, HTCAPTION, 0);
        post(w.hwnd(), WM_NCMOUSEMOVE, HTCAPTION, 0);
        post(w.hwnd(), WM_NCMOUSEMOVE, HTMINBUTTON, 0);
        post(w.hwnd(), WM_NCMOUSELEAVE, 0, 0);
        post(w.hwnd(), WM_NCMOUSELEAVE, 0, 0);
    });
    assert_eq!(
        caption_events(&events),
        [
            WindowEvent::CaptionHover(Some(CaptionButton::Maximize)),
            WindowEvent::CaptionHover(Some(CaptionButton::Close)),
            WindowEvent::CaptionHover(None),
            WindowEvent::CaptionHover(Some(CaptionButton::Minimize)),
            WindowEvent::CaptionHover(None),
        ]
    );
}

/// Sets or clears `WS_MAXIMIZE` on a window of this thread, the bit `IsZoomed` reads, without
/// showing, moving or activating it.
fn set_zoomed_style(hwnd: isize, zoomed: bool) {
    const WS_MAXIMIZE: isize = 0x0100_0000;
    assert_owned(hwnd);
    let hwnd = HWND(hwnd as *mut _);
    // SAFETY: plain query and update of the style of a window of this thread.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let style = if zoomed {
            style | WS_MAXIMIZE
        } else {
            style & !WS_MAXIMIZE
        };
        SetWindowLongPtrW(hwnd, GWL_STYLE, style);
    }
}

#[test]
fn maximized_is_reported_on_change() {
    let size = 0x12C | (0xC8 << 16);
    let events = record_in(chrome_window(), |w| {
        // The zoom state comes from the window: maximizing a hidden window would show and
        // activate it, so the test sets the style bit IsZoomed reads instead.
        set_zoomed_style(w.hwnd(), true);
        send(w.hwnd(), WM_SIZE, SIZE_MAXIMIZED, size);
        send(w.hwnd(), WM_SIZE, SIZE_MAXIMIZED, size);
        // A minimize keeps the state.
        send(w.hwnd(), WM_SIZE, SIZE_MINIMIZED as usize, 0);
        set_zoomed_style(w.hwnd(), false);
        send(w.hwnd(), WM_SIZE, SIZE_RESTORED as usize, size);
    });
    assert_eq!(
        caption_events(&events),
        [
            WindowEvent::Maximized(true),
            WindowEvent::Minimized,
            WindowEvent::Maximized(false)
        ]
    );
    // Without the custom frame nothing new is reported.
    let events = record(|w| post(w.hwnd(), WM_SIZE, SIZE_MAXIMIZED, size));
    assert!(caption_events(&events).is_empty(), "{events:?}");
}

#[test]
fn forged_maximized_size_is_not_a_maximize() {
    // The window is not zoomed: a WM_SIZE that says SIZE_MAXIMIZED reports no maximize.
    let size = 0x12C | (0xC8 << 16);
    let events = record_in(chrome_window(), |w| {
        post(w.hwnd(), WM_SIZE, SIZE_MAXIMIZED, size);
        post(w.hwnd(), WM_SIZE, SIZE_RESTORED as usize, size);
    });
    assert!(caption_events(&events).is_empty(), "{events:?}");
}

#[test]
fn focus_or_capture_loss_ends_a_caption_press() {
    let events = record_in(chrome_window(), |w| {
        post(w.hwnd(), WM_NCLBUTTONDOWN, HTCLOSE, 0);
        post(w.hwnd(), WM_KILLFOCUS, 0, 0);
        post(w.hwnd(), WM_NCLBUTTONUP, HTCLOSE, 0);
        post(w.hwnd(), WM_NCLBUTTONDOWN, HTMINBUTTON, 0);
        post(w.hwnd(), WM_CAPTURECHANGED, 0, 0);
        post(w.hwnd(), WM_NCLBUTTONUP, HTMINBUTTON, 0);
    });
    assert_eq!(
        caption_events(&events),
        [
            WindowEvent::CaptionPressed(Some(CaptionButton::Close)),
            WindowEvent::CaptionPressed(None),
            WindowEvent::CaptionPressed(Some(CaptionButton::Minimize)),
            WindowEvent::CaptionPressed(None),
        ]
    );
}

#[test]
fn dpi_change_rescales_regions() {
    let mut before = None;
    let mut after = None;
    let mut target = 0;
    record_in(chrome_window(), |w| {
        let dpi = w.dpi();
        let proposed = RECT {
            left: 0,
            top: 0,
            right: 2000,
            bottom: 1500,
        };
        before = Some((dpi, nc_calc(w, proposed), min_track(w)));
        target = if dpi == 144 { 192 } else { 144 };
        let mut rect = RECT::default();
        // SAFETY: valid window owned by this thread and a valid out pointer.
        unsafe { GetWindowRect(HWND(w.hwnd() as *mut _), &raw mut rect) }.unwrap();
        assert_owned(w.hwnd());
        // SAFETY: the window belongs to this thread; lParam points to a live RECT.
        unsafe {
            SendMessageW(
                HWND(w.hwnd() as *mut _),
                WM_DPICHANGED,
                Some(WPARAM(target | (target << 16))),
                Some(LPARAM(std::ptr::from_ref(&rect) as isize)),
            );
        }
        after = Some((nc_calc(w, proposed), min_track(w)));
    });
    let (dpi, calc, min) = before.unwrap();
    let f = frame_px(dpi);
    assert_eq!(
        (calc.left, calc.top, 2000 - calc.right, 1500 - calc.bottom),
        (f, 0, f, f)
    );
    assert_eq!(min, (px(640, dpi) + 2 * f, px(400, dpi) + f));
    let target = u32::try_from(target).unwrap();
    let (calc, min) = after.unwrap();
    let f = frame_px(target);
    assert_ne!(f, frame_px(dpi), "the frame differs between the two DPIs");
    assert_eq!(
        (calc.left, calc.top, 2000 - calc.right, 1500 - calc.bottom),
        (f, 0, f, f)
    );
    assert_eq!(min, (px(640, target) + 2 * f, px(400, target) + f));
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

#[test]
fn posted_pointer_messages_are_refused() {
    // WM_NCCALCSIZE and WM_GETMINMAXINFO carry pointers: the system refuses to queue them, so
    // their lParam always comes from a synchronous send.
    let window = chrome_window();
    assert_owned(window.hwnd());
    for (msg, wparam) in [(WM_NCCALCSIZE, 1), (WM_GETMINMAXINFO, 0)] {
        // SAFETY: the window belongs to this process; the bogus pointer is never queued.
        let posted = unsafe {
            PostMessageW(
                Some(HWND(window.hwnd() as *mut _)),
                msg,
                WPARAM(wparam),
                LPARAM(0x10),
            )
        };
        assert!(posted.is_err(), "message {msg:#x} was queued");
    }
}

#[test]
fn custom_frame_cursor_is_the_arrow_outside_the_text_area() {
    // Without a text area the I-beam is never claimed over the client area.
    let window = chrome_window();
    let r = send(
        window.hwnd(),
        WM_SETCURSOR,
        window.hwnd().cast_unsigned(),
        HTCLIENT | (isize::try_from(WM_MOUSEMOVE).unwrap() << 16),
    );
    assert_eq!(r, 0, "left to DefWindowProcW (the class arrow)");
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

/// Sends `WM_SETCURSOR` over the client area of a window of this process and returns the result.
fn set_cursor_result(hwnd: isize) -> isize {
    send(
        hwnd,
        WM_SETCURSOR,
        hwnd.cast_unsigned(),
        HTCLIENT | (isize::try_from(WM_MOUSEMOVE).unwrap() << 16),
    )
}

#[test]
fn separator_zone_shows_the_resize_cursor() {
    // The pointer position is the real one (nothing is injected), so only the handled result is
    // checked here; the zone choice is covered by the pure `cursor_kind` tests.
    let window = chrome_window();
    let mut regions = test_regions(1000);
    regions.resize = vec![(
        RectPx {
            x: 100,
            y: 50,
            w: 6,
            h: 350,
        },
        ResizeCursor::WestEast,
    )];
    regions.drag_cursor = Some(ResizeCursor::WestEast);
    window.set_chrome_regions(regions);
    assert_eq!(
        set_cursor_result(window.hwnd()),
        1,
        "handled with a resize cursor"
    );
}

#[test]
fn drag_cursor_wins_everywhere() {
    let window = chrome_window();
    window.set_chrome_regions(ChromeRegions {
        drag_cursor: Some(ResizeCursor::NorthSouth),
        ..ChromeRegions::default()
    });
    assert_eq!(set_cursor_result(window.hwnd()), 1);
}

#[test]
fn text_area_still_gets_the_ibeam() {
    let window = chrome_window();
    window.set_chrome_regions(ChromeRegions {
        text_area: Some(RectPx {
            x: -100_000,
            y: -100_000,
            w: 200_000,
            h: 200_000,
        }),
        ..ChromeRegions::default()
    });
    assert_eq!(
        set_cursor_result(window.hwnd()),
        1,
        "I-beam over a text area"
    );
}
