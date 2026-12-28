//! Mouse messages and the cursor over the text area.

use dolf_window::{
    ChromeRegions, KeyMods, MouseButton, MouseButtons, RectPx, ResizeCursor, WindowEvent,
};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, GCL_STYLE, GetClassLongPtrW, PostMessageW, SendMessageW, WM_CAPTURECHANGED,
    WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN,
    WM_RBUTTONUP, WM_SETCURSOR,
};

use super::chrome::{WM_GETMINMAXINFO, WM_NCCALCSIZE, chrome_window, test_regions};
use super::support::{SHIFT, assert_owned, hidden_window, point_lparam, post, record, send};

/// `MK_*` flags of a mouse message's wParam (winuser.h).
const MK_LBUTTON: usize = 0x0001;

const MK_RBUTTON: usize = 0x0002;

const MK_SHIFT: usize = 0x0004;

/// `HTCLIENT` hit-test code.
pub(super) const HTCLIENT: isize = 1;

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
