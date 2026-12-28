//! IME composition through IMM32 (amendment E1: Windows 11 serves every IME through IMM32, the
//! CUAS layer, so no TSF text store is needed).
//!
//! The window draws the provisional text itself, at the terminal cursor: it consumes
//! `WM_IME_STARTCOMPOSITION` (no system composition window) and reads both strings of
//! `WM_IME_COMPOSITION` from its own input context. It returns 0 without `DefWindowProcW`, so the
//! confirmed text arrives once, as `ImeCommit`, and never again as `WM_IME_CHAR`/`WM_CHAR`.
//!
//! Security (S13): the provisional text is bounded to [`MAX_COMPOSITION_CHARS`] and never
//! logged; only the confirmed text is meant for the session.

use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, CPS_CANCEL, GCS_COMPSTR, GCS_CURSORPOS,
    GCS_RESULTSTR, HIMC, IME_COMPOSITION_STRING, ImmGetCompositionStringW, ImmGetContext,
    ImmNotifyIME, ImmReleaseContext, ImmSetCandidateWindow, ImmSetCompositionWindow,
    NI_COMPOSITIONSTR,
};

use crate::WindowEvent;

/// Most characters of provisional text delivered in an `ImeComposition`; the rest is ignored
/// (S13).
pub const MAX_COMPOSITION_CHARS: usize = 256;

/// Most UTF-16 units read from one IME string. A longer string (no real IME produces one) is
/// dropped rather than read, so a context can never make the window allocate without bound.
const MAX_READ_UNITS: usize = 16_384;

/// The provisional text in `units` (UTF-16 from `GCS_COMPSTR`), bounded to
/// [`MAX_COMPOSITION_CHARS`], and the caret: `cursor_units` (from `GCS_CURSORPOS`, in UTF-16
/// units) converted to characters and clamped to the text. Unpaired surrogates are dropped.
pub(crate) fn composition_from_utf16_units(units: &[u16], cursor_units: usize) -> (String, usize) {
    let mut text = String::new();
    let mut chars = 0;
    let mut cursor = 0;
    let mut offset = 0;
    for decoded in char::decode_utf16(units.iter().copied()) {
        let start = offset;
        offset += decoded.as_ref().map_or(1, |c| c.len_utf16());
        let Ok(c) = decoded else {
            continue;
        };
        if chars == MAX_COMPOSITION_CHARS {
            break;
        }
        text.push(c);
        chars += 1;
        if start < cursor_units {
            cursor = chars;
        }
    }
    (text, cursor)
}

/// The confirmed text in `units` (UTF-16 from `GCS_RESULTSTR`), with unpaired surrogates dropped.
/// It is not cut at [`MAX_COMPOSITION_CHARS`]: it is what the user typed.
pub(crate) fn result_from_utf16_units(units: &[u16]) -> String {
    char::decode_utf16(units.iter().copied())
        .filter_map(Result::ok)
        .collect()
}

/// The window's input context, released on drop.
struct Context {
    hwnd: HWND,
    himc: HIMC,
}

impl Context {
    /// The context of `hwnd`, a window of this thread; `None` when it has none (IME disabled).
    fn of(hwnd: HWND) -> Option<Self> {
        // SAFETY: plain query; returns null when the window has no input context.
        let himc = unsafe { ImmGetContext(hwnd) };
        (!himc.is_invalid()).then_some(Self { hwnd, himc })
    }

    /// The UTF-16 string `kind`; empty when there is none or it exceeds [`MAX_READ_UNITS`].
    fn string(&self, kind: IME_COMPOSITION_STRING) -> Vec<u16> {
        // SAFETY: a live context of this thread; a null buffer with length 0 only asks for the
        // size in bytes (negative on error).
        let bytes = unsafe { ImmGetCompositionStringW(self.himc, kind, None, 0) };
        let Some(len) = usize::try_from(bytes).ok().map(|b| b / 2) else {
            return Vec::new();
        };
        if len == 0 || len > MAX_READ_UNITS {
            return Vec::new();
        }
        let mut units = vec![0u16; len];
        let capacity = u32::try_from(len * 2).unwrap_or(0);
        // SAFETY: `units` is writable for `capacity` bytes and outlives the call; the IME copies
        // at most that many.
        let copied = unsafe {
            ImmGetCompositionStringW(self.himc, kind, Some(units.as_mut_ptr().cast()), capacity)
        };
        let copied = usize::try_from(copied).map_or(0, |b| b / 2).min(len);
        units.truncate(copied);
        units
    }

    /// The caret of the provisional text, in UTF-16 units (0 on error).
    fn cursor(&self) -> usize {
        // SAFETY: a live context of this thread; GCS_CURSORPOS returns the position, not bytes,
        // and writes nothing.
        let pos = unsafe { ImmGetCompositionStringW(self.himc, GCS_CURSORPOS, None, 0) };
        usize::try_from(pos).map_or(0, |pos| pos & 0xFFFF)
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // SAFETY: the context was obtained by ImmGetContext for this window on this thread.
        let _ = unsafe { ImmReleaseContext(self.hwnd, self.himc) };
    }
}

/// The events of a `WM_IME_COMPOSITION` whose lParam carries `flags`: the confirmed text
/// (non-empty) first, then the provisional text, read from the window's own input context.
pub(crate) fn composition_events(hwnd: HWND, flags: u32) -> Vec<WindowEvent> {
    let mut events = Vec::new();
    let Some(context) = Context::of(hwnd) else {
        return events;
    };
    if flags & GCS_RESULTSTR.0 != 0 {
        let text = result_from_utf16_units(&context.string(GCS_RESULTSTR));
        if !text.is_empty() {
            events.push(WindowEvent::ImeCommit(text));
        }
    }
    if flags & GCS_COMPSTR.0 != 0 {
        let (text, cursor) =
            composition_from_utf16_units(&context.string(GCS_COMPSTR), context.cursor());
        events.push(WindowEvent::ImeComposition { text, cursor });
    }
    events
}

/// Drops what the IME of `hwnd` is composing. Without a composition, or without an input context
/// (no IME), it does nothing.
pub(crate) fn cancel(hwnd: HWND) {
    let Some(context) = Context::of(hwnd) else {
        return;
    };
    // SAFETY: a live context of this thread; the call takes no pointers. The IME may send this
    // window its composition messages before it returns. A failure means nothing was composed.
    let _ = unsafe { ImmNotifyIME(context.himc, NI_COMPOSITIONSTR, CPS_CANCEL, 0) };
}

/// Places the composition at (`x`, `y`) and keeps the candidate list off the line below it, in
/// physical client pixels. Without an input context (no IME) it does nothing.
pub(crate) fn set_area(hwnd: HWND, x: i32, y: i32, line_height: i32) {
    let Some(context) = Context::of(hwnd) else {
        return;
    };
    let bottom = y.saturating_add(line_height.max(0));
    let composition = COMPOSITIONFORM {
        dwStyle: CFS_POINT,
        ptCurrentPos: POINT { x, y },
        rcArea: RECT::default(),
    };
    let candidate = CANDIDATEFORM {
        dwIndex: 0,
        dwStyle: CFS_EXCLUDE,
        ptCurrentPos: POINT { x, y: bottom },
        rcArea: RECT {
            left: x,
            top: y,
            right: x.saturating_add(1),
            bottom,
        },
    };
    // SAFETY: a live context of this thread; both forms are initialised and outlive the calls.
    // A failure only leaves the IME windows where they were.
    unsafe {
        let _ = ImmSetCompositionWindow(context.himc, &raw const composition);
        let _ = ImmSetCandidateWindow(context.himc, &raw const candidate);
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_COMPOSITION_CHARS, composition_from_utf16_units, result_from_utf16_units};
    use crate::{Show, Window, WindowOptions};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::Input::Ime::GCS_COMPSTR;
    use windows::Win32::UI::WindowsAndMessaging::{
        SendMessageW, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
    };

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn composition_text_is_bounded() {
        let long = "x".repeat(300);
        let (text, cursor) = composition_from_utf16_units(&units(&long), 300);
        assert_eq!(MAX_COMPOSITION_CHARS, 256);
        assert_eq!(text.chars().count(), 256);
        assert_eq!(cursor, 256, "a cursor past the bound is clamped");
    }

    #[test]
    fn composition_cursor_counts_chars() {
        // The IME reports the cursor in UTF-16 units; the event carries characters.
        let (text, cursor) = composition_from_utf16_units(&units("😀あ"), 2);
        assert_eq!(text, "😀あ");
        assert_eq!(cursor, 1);
        let (_, cursor) = composition_from_utf16_units(&units("😀あ"), 3);
        assert_eq!(cursor, 2);
        let (_, cursor) = composition_from_utf16_units(&units("あい"), 0);
        assert_eq!(cursor, 0);
    }

    #[test]
    fn lone_surrogates_are_dropped() {
        let (text, cursor) = composition_from_utf16_units(&[0xD83D, 0x61, 0xDE00, 0x62], 4);
        assert_eq!(text, "ab");
        assert_eq!(cursor, 2);
        assert_eq!(result_from_utf16_units(&[0x61, 0xDE00]), "a");
    }

    #[test]
    fn result_is_not_cut_at_the_composition_bound() {
        let long = "か".repeat(300);
        assert_eq!(result_from_utf16_units(&units(&long)), long);
    }
    /// What an IME sends the window from inside the cancel.
    #[test]
    fn what_a_cancelled_composition_says_is_not_reported() {
        let window = Window::create(&WindowOptions {
            title: "dolf-window test".into(),
            client_dip: (100, 100),
            show: Show::Hidden,
            custom_frame: false,
            icon_resource: None,
            test_commands: false,
        })
        .expect("create window");
        let answer = || {
            for (msg, flags) in [
                (WM_IME_COMPOSITION, GCS_COMPSTR.0),
                (WM_IME_ENDCOMPOSITION, 0),
            ] {
                let hwnd = HWND(window.hwnd() as *mut _);
                let flags = LPARAM(isize::try_from(flags).expect("a flag"));
                // SAFETY: a window of this thread; the messages carry no pointers.
                unsafe { SendMessageW(hwnd, msg, Some(WPARAM(0)), Some(flags)) };
            }
        };
        answer();
        assert!(window.state().pop().is_some(), "reported otherwise");
        while window.state().pop().is_some() {}
        window.state().ime_cancelling.set(true);
        answer();
        assert_eq!(window.state().pop(), None);
    }
}
