//! Wakes, the marker, the test command and what an idle loop costs.

use std::thread;
use std::time::{Duration, Instant};

use dolf_window::{App, Control, Window, WindowEvent, WindowOptions, run};
use windows::Win32::Foundation::{FILETIME, HANDLE};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentThread, GetThreadTimes, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::RegisterWindowMessageW;
use windows::core::w;

use super::support::{
    SENTINEL, TIMEOUT, Until, Watchdog, hidden_options, hidden_window, marker_message, post,
    post_marker, record, record_in, send_from_other_thread,
};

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
