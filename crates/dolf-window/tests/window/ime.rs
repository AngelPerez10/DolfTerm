//! The input method.

use dolf_window::WindowEvent;

use super::support::{hidden_window, record, send};

const WM_IME_STARTCOMPOSITION: u32 = 0x010D;
const WM_IME_ENDCOMPOSITION: u32 = 0x010E;
const WM_IME_COMPOSITION: u32 = 0x010F;
const GCS_COMPSTR: isize = 0x0008;
const GCS_RESULTSTR: isize = 0x0800;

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

#[test]
fn cancelling_without_a_composition_does_nothing() {
    let events = record(|w| {
        w.cancel_composition();
        // What the IME reports later on its own still arrives.
        send(w.hwnd(), WM_IME_ENDCOMPOSITION, 0, 0);
    });
    assert_eq!(events, [WindowEvent::ImeEnd]);
    let window = hidden_window();
    window.close();
    window.cancel_composition();
}
