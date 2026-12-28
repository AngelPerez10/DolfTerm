//! The window class and the messages registered once per process.

use std::sync::OnceLock;

use windows::Win32::Foundation::HINSTANCE;
use windows::Win32::Graphics::Gdi::{BLACK_BRUSH, GetStockObject, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IDC_ARROW, IDC_IBEAM, IDC_SIZENS, IDC_SIZEWE, LoadCursorW, RegisterClassExW,
    RegisterWindowMessageW, WNDCLASS_STYLES, WNDCLASSEXW,
};
use windows::core::{PCWSTR, w};

use super::options::WindowError;
use super::procedure::wndproc;

pub(super) const CLASS_NAME: PCWSTR = w!("DolfTerm.Window");

/// Process-wide registration, done once.
pub(super) struct Globals {
    pub(super) hinstance: isize,
    pub(super) marker: u32,
    /// The shared system I-beam cursor (`HCURSOR` bits; never freed).
    pub(super) ibeam: isize,
    /// The shared system west-east and north-south resize cursors (`HCURSOR` bits).
    pub(super) size_we: isize,
    pub(super) size_ns: isize,
}

pub(super) fn globals() -> Result<&'static Globals, WindowError> {
    static GLOBALS: OnceLock<Result<Globals, WindowError>> = OnceLock::new();
    GLOBALS.get_or_init(register).as_ref().map_err(|e| *e)
}

fn register() -> Result<Globals, WindowError> {
    // Fails with ERROR_ACCESS_DENIED when the awareness is already set (by an earlier call or
    // the manifest); either way the process ends up per-monitor aware, so the result is ignored.
    // SAFETY: no pointers; only sets a process-wide default.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    // SAFETY: a null module name returns the handle of the executable; nothing is freed.
    let module = unsafe { GetModuleHandleW(None) }
        .map_err(|e| WindowError::win32("GetModuleHandleW", &e))?;
    let hinstance = HINSTANCE(module.0);
    // SAFETY: IDC_ARROW is a predefined system cursor; no instance is needed.
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }
        .map_err(|e| WindowError::win32("LoadCursorW", &e))?;
    // SAFETY: IDC_IBEAM is a predefined system cursor; no instance is needed.
    let ibeam = unsafe { LoadCursorW(None, IDC_IBEAM) }
        .map_err(|e| WindowError::win32("LoadCursorW", &e))?;
    // SAFETY: IDC_SIZEWE is a predefined system cursor; no instance is needed.
    let size_we = unsafe { LoadCursorW(None, IDC_SIZEWE) }
        .map_err(|e| WindowError::win32("LoadCursorW", &e))?;
    // SAFETY: IDC_SIZENS is a predefined system cursor; no instance is needed.
    let size_ns = unsafe { LoadCursorW(None, IDC_SIZENS) }
        .map_err(|e| WindowError::win32("LoadCursorW", &e))?;
    let class = WNDCLASSEXW {
        cbSize: u32::try_from(size_of::<WNDCLASSEXW>()).unwrap_or(u32::MAX),
        // No CS_DBLCLKS: every press arrives as WM_*BUTTONDOWN and `ClickCounter` counts them.
        style: WNDCLASS_STYLES(0),
        lpfnWndProc: Some(wndproc),
        hInstance: hinstance,
        hCursor: cursor,
        // SAFETY: stock objects are owned by the system and never freed.
        hbrBackground: HBRUSH(unsafe { GetStockObject(BLACK_BRUSH) }.0),
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    // SAFETY: `class` is fully initialised and its strings are 'static.
    if unsafe { RegisterClassExW(&raw const class) } == 0 {
        return Err(WindowError::last_error("RegisterClassExW"));
    }
    // SAFETY: a NUL-terminated wide string literal.
    let marker = unsafe { RegisterWindowMessageW(w!("DolfTerm.MetricsMark")) };
    if marker == 0 {
        return Err(WindowError::last_error("RegisterWindowMessageW"));
    }
    Ok(Globals {
        hinstance: hinstance.0 as isize,
        marker,
        ibeam: ibeam.0 as isize,
        size_we: size_we.0 as isize,
        size_ns: size_ns.0 as isize,
    })
}

/// The id of `"DolfTerm.TestCommand"` when `enabled` in a debug build; `None` otherwise.
#[cfg(debug_assertions)]
pub(super) fn test_command_message(enabled: bool) -> Result<Option<u32>, WindowError> {
    if !enabled {
        return Ok(None);
    }
    // SAFETY: a NUL-terminated wide string literal.
    let id = unsafe { RegisterWindowMessageW(w!("DolfTerm.TestCommand")) };
    if id == 0 {
        return Err(WindowError::last_error("RegisterWindowMessageW"));
    }
    Ok(Some(id))
}

/// Release builds never register the test command.
#[cfg(not(debug_assertions))]
#[allow(clippy::unnecessary_wraps)] // same signature as the debug version
pub(super) fn test_command_message(_enabled: bool) -> Result<Option<u32>, WindowError> {
    Ok(None)
}
