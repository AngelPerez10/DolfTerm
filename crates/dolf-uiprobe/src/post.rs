//! Messages to a window, after checking whose it is.

use dolf_platform::PlatformError;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC, MapVirtualKeyW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostMessageW, RegisterWindowMessageW, WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_KEYDOWN,
    WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETFOCUS, WM_SYSCOMMAND,
    WM_SYSKEYDOWN,
};

use super::{as_hwnd, last_error, window_pid};

/// Fails unless `hwnd` is a live window of `owner_pid`.
pub(super) fn ensure_owned(hwnd: isize, owner_pid: u32) -> Result<HWND, PlatformError> {
    match window_pid(hwnd) {
        Some(pid) if pid == owner_pid => Ok(as_hwnd(hwnd)),
        Some(_) => Err(PlatformError::WindowNotOwned { hwnd, owner_pid }),
        None => Err(last_error("GetWindowThreadProcessId")),
    }
}

fn post(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> Result<(), PlatformError> {
    // SAFETY: the message carries no pointers; a stale handle only makes the call fail.
    if unsafe { PostMessageW(hwnd, msg, wparam, lparam) } == 0 {
        return Err(last_error("PostMessageW"));
    }
    Ok(())
}

/// Posts `ch` as `WM_CHAR` (two messages for a character outside the BMP).
///
/// # Errors
/// [`PlatformError::WindowNotOwned`] if `hwnd` is not a window of `owner_pid`;
/// [`PlatformError::Win32`] if it is not a window or the post fails.
pub fn post_char(hwnd: isize, owner_pid: u32, ch: char) -> Result<(), PlatformError> {
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    let mut units = [0u16; 2];
    for unit in ch.encode_utf16(&mut units) {
        post(hwnd, WM_CHAR, usize::from(*unit), 1)?;
    }
    Ok(())
}

/// Posts a key press and release of virtual key `vk` (`WM_KEYDOWN` then `WM_KEYUP`).
///
/// # Errors
/// As [`post_char`].
pub fn post_key(hwnd: isize, owner_pid: u32, vk: u16) -> Result<(), PlatformError> {
    post_key_event(hwnd, owner_pid, vk, KeyStep::Down)?;
    post_key_event(hwnd, owner_pid, vk, KeyStep::Up)
}

/// One message of a key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyStep {
    Down,
    /// The auto-repeat of a key that is down.
    Repeat,
    /// The key goes down with `Alt` held (`WM_SYSKEYDOWN`).
    AltDown,
    Up,
}

/// Posts one message of the virtual key `vk`, to hold it across other events. The window's loop
/// makes the character of a key-down, as it does with a real key.
///
/// # Errors
/// As [`post_char`].
pub fn post_key_event(
    hwnd: isize,
    owner_pid: u32,
    vk: u16,
    step: KeyStep,
) -> Result<(), PlatformError> {
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    // SAFETY: plain query of the current keyboard layout.
    let scan = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } & 0xFF;
    // Bit 29: Alt is held; bit 30: the key was down before; bit 31: it is released.
    let (msg, flags) = match step {
        KeyStep::Down => (WM_KEYDOWN, 0),
        KeyStep::Repeat => (WM_KEYDOWN, 1 << 30),
        KeyStep::AltDown => (WM_SYSKEYDOWN, 1 << 29),
        KeyStep::Up => (WM_KEYUP, 0b11 << 30),
    };
    // Repeat count 1 and the scan code in bits 16-23.
    let bits: u32 = 1 | (scan << 16) | flags;
    // lParam is the 32-bit pattern sign-extended (bit 31 is set for a key-up).
    let lparam = isize::try_from(bits.cast_signed()).unwrap_or(1);
    post(hwnd, msg, usize::from(vk), lparam)
}

/// The mouse messages [`post_mouse`] may send.
const MOUSE_MESSAGES: [u32; 8] = [
    WM_MOUSEMOVE,
    WM_LBUTTONDOWN,
    WM_LBUTTONUP,
    WM_MBUTTONDOWN,
    WM_MBUTTONUP,
    WM_RBUTTONDOWN,
    WM_RBUTTONUP,
    WM_MOUSEWHEEL,
];

/// `ERROR_INVALID_PARAMETER`: the reported code for a refused message or point.
pub(super) const ERROR_INVALID_PARAMETER: u32 = 87;

/// Posts the mouse message `msg` with `wparam` (the `MK_*` flags, and for `WM_MOUSEWHEEL` the
/// wheel delta in the high word) and the point (`x`, `y`) packed into lParam. The point is in
/// client coordinates, except for `WM_MOUSEWHEEL`, whose point is in screen coordinates.
///
/// Only `WM_MOUSEMOVE`, `WM_LBUTTONDOWN`/`UP`, `WM_MBUTTONDOWN`/`UP`, `WM_RBUTTONDOWN`/`UP`
/// and `WM_MOUSEWHEEL` are sent; any other message, or a coordinate outside the signed 16-bit
/// range a mouse message can carry, is refused without sending anything.
///
/// # Errors
/// As [`post_char`]; [`PlatformError::Win32`] with `ERROR_INVALID_PARAMETER` for a refused
/// message or point.
pub fn post_mouse(
    hwnd: isize,
    owner_pid: u32,
    msg: u32,
    wparam: usize,
    x: i32,
    y: i32,
) -> Result<(), PlatformError> {
    let invalid = PlatformError::Win32 {
        call: "post_mouse",
        code: ERROR_INVALID_PARAMETER,
    };
    if !MOUSE_MESSAGES.contains(&msg) {
        return Err(invalid);
    }
    let (Ok(x), Ok(y)) = (i16::try_from(x), i16::try_from(y)) else {
        return Err(invalid);
    };
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    // MAKELPARAM: x in the low word, y in the high word, as the 32-bit pattern sign-extended.
    let bits = u32::from(x.cast_unsigned()) | (u32::from(y.cast_unsigned()) << 16);
    post(
        hwnd,
        msg,
        wparam,
        isize::try_from(bits.cast_signed()).unwrap_or(0),
    )
}

/// Posts `WM_SETFOCUS` (with no previous focus window), which the window procedure turns into
/// the focus event of a real activation.
///
/// Posting the message does not change the system's keyboard focus or the foreground window:
/// only the window under test is told it has the focus, and the user's window keeps it.
///
/// # Errors
/// As [`post_char`].
pub fn post_focus(hwnd: isize, owner_pid: u32) -> Result<(), PlatformError> {
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    post(hwnd, WM_SETFOCUS, 0, 0)
}

/// Posts `WM_KILLFOCUS` (with no next focus window), which the window procedure turns into the
/// focus loss of a real deactivation. Like [`post_focus`], it changes nothing else.
///
/// # Errors
/// As [`post_char`].
pub fn post_kill_focus(hwnd: isize, owner_pid: u32) -> Result<(), PlatformError> {
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    post(hwnd, WM_KILLFOCUS, 0, 0)
}

/// Posts `WM_CAPTURECHANGED` (with no new capture window), which the window procedure handles
/// as a lost mouse capture: with buttons held it cancels the press. Like [`post_focus`], it
/// changes nothing else (the system's capture is not touched).
///
/// # Errors
/// As [`post_char`].
pub fn post_capture_lost(hwnd: isize, owner_pid: u32) -> Result<(), PlatformError> {
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    post(hwnd, WM_CAPTURECHANGED, 0, 0)
}

/// Posts `WM_CLOSE` (what the title bar's X button produces).
///
/// # Errors
/// As [`post_char`].
pub fn post_close(hwnd: isize, owner_pid: u32) -> Result<(), PlatformError> {
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    post(hwnd, WM_CLOSE, 0, 0)
}

/// Posts `WM_SYSCOMMAND` with `cmd` (for example `SC_MINIMIZE` = `0xF020`, `SC_RESTORE` =
/// `0xF120`).
///
/// # Errors
/// As [`post_char`].
pub fn post_syscommand(hwnd: isize, owner_pid: u32, cmd: usize) -> Result<(), PlatformError> {
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    post(hwnd, WM_SYSCOMMAND, cmd, 0)
}

/// Posts the registered window message `name` with `wparam`.
///
/// # Errors
/// As [`post_char`]; [`PlatformError::Win32`] if the message cannot be registered.
pub fn post_registered(
    hwnd: isize,
    owner_pid: u32,
    name: &str,
    wparam: usize,
) -> Result<(), PlatformError> {
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    // SAFETY: `wide` is NUL-terminated and outlives the call.
    let msg = unsafe { RegisterWindowMessageW(wide.as_ptr()) };
    if msg == 0 {
        return Err(last_error("RegisterWindowMessageW"));
    }
    post(hwnd, msg, wparam, 0)
}

/// Posts the registered `"DolfTerm.TestCommand"` with `cmd` in wParam (1 = new tab, 2 = close
/// tab, 3 = next tab, 4 = previous tab). Only a debug `dolfterm` launched with
/// `--test-host-dir` acts on it; any other build or launch ignores it.
///
/// # Errors
/// As [`post_registered`].
pub fn post_test_command(hwnd: isize, owner_pid: u32, cmd: u32) -> Result<(), PlatformError> {
    post_registered(hwnd, owner_pid, "DolfTerm.TestCommand", cmd as usize)
}
