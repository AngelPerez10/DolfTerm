//! Bounded Windows clipboard text read and write (`CF_UNICODETEXT`).
//!
//! Nothing here logs clipboard content; only lengths and error codes may ever be reported.

use std::time::Duration;

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_WINDOW_HANDLE, GetLastError, GlobalFree, HWND,
};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows_sys::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

/// Maximum number of `OpenClipboard` attempts before giving up with [`ClipboardError::Busy`].
pub const OPEN_ATTEMPTS: u32 = 10;
/// Pause between `OpenClipboard` attempts.
pub const OPEN_RETRY: Duration = Duration::from_millis(5);

/// Errors raised by clipboard access.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ClipboardError {
    /// Another process kept the clipboard open through every retry.
    #[error("the clipboard is held by another process")]
    Busy,
    /// The clipboard text exceeds the allowed size.
    #[error("clipboard text is too large ({units} UTF-16 units)")]
    TooLarge {
        /// UTF-16 units in the clipboard block.
        units: usize,
    },
    /// A Win32 call failed; `code` is the `GetLastError` value.
    #[error("{call} failed with Win32 error {code}")]
    Win32 {
        /// Name of the failing API.
        call: &'static str,
        /// Error code reported by the system.
        code: u32,
    },
}

fn last_error(call: &'static str) -> ClipboardError {
    // SAFETY: GetLastError has no preconditions; it reads the calling thread's error slot.
    let code = unsafe { GetLastError() };
    ClipboardError::Win32 { call, code }
}

/// Whether `units` UTF-16 units exceed what `max_bytes` allows (`max_bytes / 2` units).
pub(crate) fn exceeds_limit(units: usize, max_bytes: usize) -> bool {
    units > max_bytes / 2
}

/// UTF-16 units that fit in a global block of `size` bytes.
pub(crate) fn units_in_global_size(size: usize) -> usize {
    size / 2
}

/// Converts `text` to clipboard UTF-16: every `\n` not preceded by `\r` becomes `\r\n`, and a
/// terminating NUL is appended.
pub(crate) fn to_clipboard_utf16(text: &str) -> Vec<u16> {
    let mut out = Vec::with_capacity(text.len() + 1);
    let mut prev_cr = false;
    for unit in text.encode_utf16() {
        if unit == u16::from(b'\n') && !prev_cr {
            out.push(u16::from(b'\r'));
        }
        prev_cr = unit == u16::from(b'\r');
        out.push(unit);
    }
    out.push(0);
    out
}

/// Closes the clipboard when dropped, on every path.
struct ClipboardGuard;

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: a guard exists only after a successful OpenClipboard on this thread.
        unsafe { CloseClipboard() };
    }
}

/// Opens the clipboard for `owner_hwnd`, which must be non-null: a NULL owner does not conflict
/// with another NULL-owner session and could close it on drop.
fn open_clipboard(owner_hwnd: isize) -> Result<ClipboardGuard, ClipboardError> {
    if owner_hwnd == 0 {
        return Err(ClipboardError::Win32 {
            call: "OpenClipboard",
            code: ERROR_INVALID_WINDOW_HANDLE,
        });
    }
    let owner = owner_hwnd as HWND;
    let mut last = 0;
    for attempt in 0..OPEN_ATTEMPTS {
        // SAFETY: `owner` is a non-null window handle supplied by the caller (NULL was rejected
        // above); a stale handle only makes the call fail, and the call stores no pointers.
        if unsafe { OpenClipboard(owner) } != 0 {
            return Ok(ClipboardGuard);
        }
        // SAFETY: GetLastError has no preconditions.
        last = unsafe { GetLastError() };
        if attempt + 1 < OPEN_ATTEMPTS {
            std::thread::sleep(OPEN_RETRY);
        }
    }
    if last == ERROR_ACCESS_DENIED {
        Err(ClipboardError::Busy)
    } else {
        Err(ClipboardError::Win32 {
            call: "OpenClipboard",
            code: last,
        })
    }
}

/// Reads the clipboard as text, opening it for `owner_hwnd` (a window of this process; NULL is
/// rejected).
///
/// Returns `Ok(None)` when there is no `CF_UNICODETEXT` data. The block size is checked before
/// any copy: more than `max_bytes / 2` UTF-16 units fail with [`ClipboardError::TooLarge`].
///
/// # Errors
/// [`ClipboardError::Busy`], [`ClipboardError::TooLarge`] or [`ClipboardError::Win32`].
pub fn read_text(owner_hwnd: isize, max_bytes: usize) -> Result<Option<String>, ClipboardError> {
    let _guard = open_clipboard(owner_hwnd)?;
    // SAFETY: the clipboard is open on this thread; the call takes only a format id.
    if unsafe { IsClipboardFormatAvailable(u32::from(CF_UNICODETEXT)) } == 0 {
        return Ok(None);
    }
    // SAFETY: the clipboard is open; the returned handle stays owned by the system and is only
    // used while the clipboard remains open (the guard outlives this function body).
    let handle = unsafe { GetClipboardData(u32::from(CF_UNICODETEXT)) };
    if handle.is_null() {
        return Err(last_error("GetClipboardData"));
    }
    // SAFETY: `handle` is a valid global memory handle from GetClipboardData.
    let units = units_in_global_size(unsafe { GlobalSize(handle) });
    if exceeds_limit(units, max_bytes) {
        return Err(ClipboardError::TooLarge { units });
    }
    // SAFETY: `handle` is a valid movable global block; the lock is released below.
    let ptr = unsafe { GlobalLock(handle) }.cast::<u16>();
    if ptr.is_null() {
        return Err(last_error("GlobalLock"));
    }
    // SAFETY: the locked block is at least `units * 2` bytes (GlobalSize / 2, rounded down) and
    // u16-aligned (global blocks are at least 8-byte aligned); it is not mutated while locked
    // and the clipboard is held open, and the text is copied out before GlobalUnlock.
    let text = unsafe {
        let slice = std::slice::from_raw_parts(ptr, units);
        let end = slice.iter().position(|&u| u == 0).unwrap_or(units);
        String::from_utf16_lossy(&slice[..end])
    };
    // SAFETY: paired with the successful GlobalLock above; the slice no longer exists.
    unsafe { GlobalUnlock(handle) };
    Ok(Some(text))
}

/// Replaces the clipboard contents with `text` (LF becomes CRLF).
///
/// `owner_hwnd` must be a valid window of this process; NULL is rejected before any clipboard call.
///
/// # Errors
/// [`ClipboardError::Busy`] or [`ClipboardError::Win32`].
pub fn write_text(owner_hwnd: isize, text: &str) -> Result<(), ClipboardError> {
    if owner_hwnd == 0 {
        return Err(ClipboardError::Win32 {
            call: "OpenClipboard",
            code: ERROR_INVALID_WINDOW_HANDLE,
        });
    }
    let wide = to_clipboard_utf16(text);
    let bytes = wide.len() * 2;
    // SAFETY: plain allocation request; the result is checked for NULL.
    let mem = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes) };
    if mem.is_null() {
        return Err(last_error("GlobalAlloc"));
    }
    // SAFETY: `mem` is a valid movable block of `bytes` bytes; unlocked below on all paths.
    let dst = unsafe { GlobalLock(mem) }.cast::<u16>();
    if dst.is_null() {
        let err = last_error("GlobalLock");
        // SAFETY: `mem` was allocated above and is not owned by anything else.
        unsafe { GlobalFree(mem) };
        return Err(err);
    }
    // SAFETY: `dst` points to `bytes` writable bytes (wide.len() u16 units), the source is a
    // distinct allocation, and the block is unlocked right after the copy.
    unsafe {
        std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
        GlobalUnlock(mem);
    }

    let guard = match open_clipboard(owner_hwnd) {
        Ok(g) => g,
        Err(e) => {
            // SAFETY: `mem` was never handed to the system.
            unsafe { GlobalFree(mem) };
            return Err(e);
        }
    };
    // SAFETY: the clipboard is open with the given owner.
    if unsafe { EmptyClipboard() } == 0 {
        let err = last_error("EmptyClipboard");
        // SAFETY: `mem` was never handed to the system.
        unsafe { GlobalFree(mem) };
        return Err(err);
    }
    // SAFETY: the clipboard is open and owned; `mem` is a movable block. On success the system
    // owns it and it must not be freed.
    if unsafe { SetClipboardData(u32::from(CF_UNICODETEXT), mem) }.is_null() {
        let err = last_error("SetClipboardData");
        // SAFETY: SetClipboardData failed, so ownership stayed with us.
        unsafe { GlobalFree(mem) };
        return Err(err);
    }
    drop(guard);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, OpenClipboard};

    fn utf16(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn lf_becomes_crlf_and_crlf_is_kept() {
        let mut want = utf16("a\r\nb\r\nc");
        want.push(0);
        assert_eq!(to_clipboard_utf16("a\nb\r\nc"), want);
    }

    #[test]
    fn utf16_round_trip_of_non_bmp() {
        let got = to_clipboard_utf16("\u{1F600}é");
        assert_eq!(got, vec![0xD83D, 0xDE00, 0x00E9, 0]);
    }

    #[test]
    fn too_large_check_is_pure() {
        // max_bytes / 2 UTF-16 units are allowed, one more is not.
        assert!(!exceeds_limit(4, 8));
        assert!(exceeds_limit(5, 8));
        assert!(!exceeds_limit(0, 0));
        assert!(exceeds_limit(1, 1));
    }

    #[test]
    fn units_in_global_size_halves_and_rounds_down() {
        assert_eq!(units_in_global_size(0), 0);
        assert_eq!(units_in_global_size(7), 3);
        assert_eq!(units_in_global_size(8), 4);
    }

    use windows_sys::Win32::Foundation::{ERROR_INVALID_WINDOW_HANDLE, HWND};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE,
    };

    /// Creates a message-only window of the predefined STATIC class on the calling thread.
    fn message_window() -> HWND {
        let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
        // SAFETY: the predefined STATIC class with a message-only parent and no other pointers.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        };
        assert!(!hwnd.is_null());
        hwnd
    }

    #[test]
    fn null_owner_is_rejected_without_touching_the_clipboard() {
        let want = ClipboardError::Win32 {
            call: "OpenClipboard",
            code: ERROR_INVALID_WINDOW_HANDLE,
        };
        assert_eq!(read_text(0, 1 << 20), Err(want));
        let want = ClipboardError::Win32 {
            call: "OpenClipboard",
            code: ERROR_INVALID_WINDOW_HANDLE,
        };
        assert_eq!(write_text(0, "x"), Err(want));
    }

    #[test]
    fn read_text_reports_busy_when_clipboard_is_held() {
        let (held_tx, held_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let holder = std::thread::spawn(move || {
            let hwnd = message_window();
            // SAFETY: `hwnd` is a live window of this thread; the clipboard is closed on this
            // same thread below. Nothing is emptied or written, so the user's clipboard
            // content is untouched.
            let opened = unsafe { OpenClipboard(hwnd) } != 0;
            held_tx.send(opened).unwrap();
            // Keep it open until the reader is done (or the sender is dropped).
            let _ = release_rx.recv();
            if opened {
                // SAFETY: paired with the successful OpenClipboard above on this thread.
                unsafe { CloseClipboard() };
            }
            // SAFETY: `hwnd` was created above on this thread and is destroyed once.
            unsafe { DestroyWindow(hwnd) };
        });
        let opened = held_rx.recv().unwrap();
        let (r, elapsed) = if opened {
            let reader = message_window();
            let start = Instant::now();
            let r = read_text(reader as isize, 1 << 20);
            let elapsed = start.elapsed();
            // SAFETY: `reader` was created above on this thread and is destroyed once.
            unsafe { DestroyWindow(reader) };
            (r, elapsed)
        } else {
            (Ok(None), Duration::ZERO)
        };
        release_tx.send(()).unwrap();
        holder.join().unwrap();
        assert!(opened, "the holder could not open the clipboard");
        assert_eq!(r, Err(ClipboardError::Busy));
        assert!(elapsed < Duration::from_millis(200), "took {elapsed:?}");
    }

    #[test]
    #[ignore = "overwrites the user's clipboard; run by hand"]
    fn write_then_read_round_trip() {
        let hwnd = message_window();
        let wrote = write_text(hwnd as isize, "dolf\nterm");
        let read = read_text(hwnd as isize, 1 << 20);
        let small = read_text(hwnd as isize, 4);
        // SAFETY: hwnd was created above on this thread and is destroyed once.
        unsafe { DestroyWindow(hwnd) };
        wrote.unwrap();
        assert_eq!(read.unwrap().as_deref(), Some("dolf\r\nterm"));
        assert!(matches!(small, Err(ClipboardError::TooLarge { .. })));
    }
}
