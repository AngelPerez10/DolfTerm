//! Test-only helpers that drive and inspect *another* process: find its window, post input and
//! close messages to it, list its child processes and read its mitigation policies.
//!
//! A crate of its own that the production binary never depends on (security rule S4): only
//! dev-dependencies (the integration tests of `dolf-app`) and the measurement tool `dolf-uibench`
//! use it. Nothing here injects global input: every message goes with `PostMessageW` to one
//! window, and each `post_*` function first checks that the window belongs to `owner_pid`,
//! returning [`PlatformError::WindowNotOwned`] without sending anything otherwise.
//!
//! The ownership check has a theoretical race: the window can be destroyed and its handle reused
//! by another process between the check and the post. That is acceptable for a test tool (the
//! window under test is alive for the whole test) and cannot be closed from user mode.

// unsafe is permitted in this crate only; see ARCHITECTURE.md section 9.
#![allow(unsafe_code)]

mod access;
mod capture;
mod post;
mod process;
mod window;

pub use access::{
    AccessChange, AccessClient, AccessElement, AccessListener, TextBy, TextCursor, TextFound,
};
pub use capture::{Capture, capture_client};
pub use dolf_platform::PlatformError;
pub use post::{
    KeyStep, post_capture_lost, post_char, post_close, post_focus, post_key, post_key_event,
    post_kill_focus, post_mouse, post_registered, post_syscommand, post_test_command,
};
pub use process::{
    ChildProcess, GuiMitigations, WatchedProcess, child_processes, process_mitigations,
};
pub use window::{
    client_size, client_to_screen, desktop_window, find_window_of_process, nc_hit_test, window_dpi,
    window_icon, window_text,
};
use windows_sys::Win32::Foundation::{GetLastError, HWND};
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

fn last_error(call: &'static str) -> PlatformError {
    // SAFETY: GetLastError has no preconditions.
    let code = unsafe { GetLastError() };
    PlatformError::Win32 { call, code }
}

fn as_hwnd(hwnd: isize) -> HWND {
    hwnd as HWND
}

/// Process id owning `hwnd`, or `None` if it is not a window.
fn window_pid(hwnd: isize) -> Option<u32> {
    let mut pid = 0u32;
    // SAFETY: plain query; an invalid handle makes it return 0 and leaves `pid` untouched.
    let thread = unsafe { GetWindowThreadProcessId(as_hwnd(hwnd), &raw mut pid) };
    (thread != 0).then_some(pid)
}

/// Makes this process per-monitor DPI aware, so that client sizes, captures
/// ([`capture_client`]) and coordinate mappings ([`client_to_screen`], [`nc_hit_test`]) are in
/// the window's physical pixels: the ones its mouse messages and `GetDpiForWindow` use. Without
/// it, a DPI-unaware test process gets values the system scales, and a capture of a window on a
/// scaled monitor shows only its top-left corner.
///
/// Call it before using the helpers (the integration tests do it when they launch the app, and
/// `dolf-uibench` at start). Only the first call does anything; it changes no window and never
/// fails visibly (if the awareness was already set, it stays as it was).
pub fn init_dpi_awareness() {
    use windows_sys::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: only sets the process-wide default awareness; the result is ignored (it
        // fails when the awareness was already set, which leaves it as it was).
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    });
}
