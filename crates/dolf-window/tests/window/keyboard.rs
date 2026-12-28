//! Characters and keys.

use dolf_window::{App, Control, KeyInput, KeyMods, Window, WindowEvent, run};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    EnableMenuItem, GetSystemMenu, MF_BYCOMMAND, MF_GRAYED, SC_CLOSE, WM_CHAR, WM_KEYDOWN,
    WM_SYSCHAR, WM_SYSKEYDOWN,
};

use super::support::{TIMEOUT, Watchdog, hidden_window, post, record};

const VK_LEFT: u16 = 0x25;

const VK_F4: u16 = 0x73;

/// Bit 29 of a key message's lParam: the Alt key was down (context code).
const ALT_CONTEXT: isize = 1 << 29;

/// Bit 30 of a key message's lParam: the key was already down (auto-repeat).
const PREVIOUS_STATE: isize = 1 << 30;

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

fn key_ups(events: &[WindowEvent]) -> Vec<KeyInput> {
    events
        .iter()
        .filter_map(|e| match e {
            WindowEvent::KeyUp(k) => Some(*k),
            _ => None,
        })
        .collect()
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
