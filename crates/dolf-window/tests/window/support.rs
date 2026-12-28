//! Hidden windows, a watchdog and the messages the tests post.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use dolf_window::{App, Control, KeyMods, Show, Window, WindowEvent, WindowOptions, run};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowTextW, GetWindowThreadProcessId, IsWindow, PostMessageW, RegisterWindowMessageW,
    SMTO_BLOCK, SendMessageTimeoutW, SendMessageW, WM_COPYDATA,
};
use windows::core::w;

/// Marker value that ends a test run once everything posted before it was handled.
pub(super) const SENTINEL: u32 = 1;

/// Marker value posted by the watchdog when a test overruns its deadline.
pub(super) const TIMEOUT: u32 = 0xDEAD;
pub(super) const DEADLINE: Duration = Duration::from_secs(5);

pub(super) fn hidden_options() -> WindowOptions {
    WindowOptions {
        title: "dolf-window test".into(),
        client_dip: (400, 300),
        show: Show::Hidden,
        custom_frame: false,
        icon_resource: None,
        test_commands: false,
    }
}

pub(super) fn hidden_window() -> Window {
    Window::create(&hidden_options()).expect("create window")
}

pub(super) fn marker_message() -> u32 {
    // SAFETY: the argument is a valid NUL-terminated wide string literal.
    let id = unsafe { RegisterWindowMessageW(w!("DolfTerm.MetricsMark")) };
    assert_ne!(id, 0);
    id
}

pub(super) fn is_window(hwnd: isize) -> bool {
    // SAFETY: plain query on a window handle; an invalid one returns FALSE.
    unsafe { IsWindow(Some(HWND(hwnd as *mut _))) }.as_bool()
}

/// Panics unless `hwnd` is a live window owned by this process.
pub(super) fn assert_owned(hwnd: isize) {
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

pub(super) fn post(hwnd: isize, msg: u32, wparam: usize, lparam: isize) {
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

pub(super) fn post_marker(hwnd: isize, value: u32) {
    post(hwnd, marker_message(), value as usize, 0);
}

/// Posts `TIMEOUT` to the window unless dropped (i.e. the test finished) before the deadline.
pub(super) struct Watchdog {
    done: Option<mpsc::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Watchdog {
    pub(super) fn new(hwnd: isize) -> Self {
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
pub(super) struct Recorder {
    pub(super) events: Vec<WindowEvent>,
    pub(super) timed_out: bool,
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
pub(super) fn record(send: impl FnOnce(&Window)) -> Vec<WindowEvent> {
    record_in(hidden_window(), send)
}

pub(super) fn send_copydata_same_thread(hwnd: isize, payload: &[u8]) {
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

pub(super) fn window_text(hwnd: isize) -> String {
    let mut buf = [0u16; 512];
    // SAFETY: a window of this thread; the buffer and its length match.
    let n = unsafe { GetWindowTextW(HWND(hwnd as *mut _), &mut buf) };
    String::from_utf16_lossy(&buf[..usize::try_from(n).unwrap()])
}

/// Exits on the first event that `done` accepts (or on the timeout marker) and records the rest.
pub(super) struct Until {
    done: fn(&WindowEvent) -> bool,
    events: Vec<WindowEvent>,
    pub(super) finished: bool,
    pub(super) timed_out: bool,
}

impl Until {
    pub(super) fn new(done: fn(&WindowEvent) -> bool) -> Self {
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

pub(super) fn send_from_other_thread(hwnd: isize, msg: u32, wparam: usize) {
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

pub(super) const SHIFT: KeyMods = KeyMods {
    shift: true,
    ctrl: false,
    alt: false,
    alt_gr: false,
};

/// A mouse message's lParam: signed 16-bit x and y (`MAKELPARAM`).
pub(super) fn point_lparam(x: i32, y: i32) -> isize {
    let word = |v: i32| usize::from(i16::try_from(v).unwrap().cast_unsigned());
    ((word(y) << 16) | word(x)).cast_signed()
}

/// Sends `msg` to `hwnd` from its own thread and returns the window procedure's result.
pub(super) fn send(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize {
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

/// [`record`] with a window of the caller's choosing.
#[allow(clippy::needless_pass_by_value)] // the window is dropped (destroyed) at the end
pub(super) fn record_in(window: Window, send: impl FnOnce(&Window)) -> Vec<WindowEvent> {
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
