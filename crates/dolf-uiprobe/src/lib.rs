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

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::SystemServices::{
    PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY, PROCESS_MITIGATION_IMAGE_LOAD_POLICY,
    PROCESS_MITIGATION_STRICT_HANDLE_CHECK_POLICY,
};
use windows_sys::Win32::System::Threading::{
    GetProcessMitigationPolicy, OpenProcess, PROCESS_MITIGATION_POLICY, PROCESS_QUERY_INFORMATION,
    PROCESS_SYNCHRONIZE, ProcessExtensionPointDisablePolicy, ProcessImageLoadPolicy,
    ProcessStrictHandleCheckPolicy, WaitForSingleObject,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_VSC, MapVirtualKeyW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GCLP_HICON, GW_OWNER, GetClassLongPtrW, GetDesktopWindow, GetWindow,
    GetWindowTextW, GetWindowThreadProcessId, ICON_BIG, IsWindowVisible, PostMessageW,
    RegisterWindowMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_CAPTURECHANGED, WM_CHAR,
    WM_CLOSE, WM_GETICON, WM_KEYDOWN, WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SETFOCUS, WM_SYSCOMMAND,
};
use windows_sys::core::BOOL;

pub use dolf_platform::PlatformError;

/// `PROCESS_MITIGATION_STRICT_HANDLE_CHECK_POLICY` bits set by
/// `dolf_platform::harden_gui_process`: `RaiseExceptionOnInvalidHandleReference` and
/// `HandleExceptionsPermanentlyEnabled`.
const STRICT_HANDLE_FLAGS: u32 = 0b11;

/// How often [`find_window_of_process`] looks again.
const POLL: Duration = Duration::from_millis(20);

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

/// Fails unless `hwnd` is a live window of `owner_pid`.
fn ensure_owned(hwnd: isize, owner_pid: u32) -> Result<HWND, PlatformError> {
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

struct Search {
    pid: u32,
    found: Option<isize>,
}

unsafe extern "system" fn visit(hwnd: HWND, lparam: LPARAM) -> BOOL {
    // SAFETY: `lparam` is the address of the live `Search` passed to EnumWindows below, which
    // is borrowed exclusively for the duration of the enumeration.
    let search = unsafe { &mut *(lparam as *mut Search) };
    let id = hwnd as isize;
    // SAFETY: plain queries on a window handle given by EnumWindows.
    let (visible, owner) = unsafe { (IsWindowVisible(hwnd) != 0, GetWindow(hwnd, GW_OWNER)) };
    if visible && owner.is_null() && window_pid(id) == Some(search.pid) {
        search.found = Some(id);
        return 0;
    }
    1
}

/// The first visible, unowned top-level window of process `pid`, waiting up to `timeout` for it
/// to appear.
#[must_use]
pub fn find_window_of_process(pid: u32, timeout: Duration) -> Option<isize> {
    let deadline = Instant::now() + timeout;
    loop {
        let mut search = Search { pid, found: None };
        // SAFETY: `visit` matches WNDENUMPROC and only dereferences the `Search` passed here,
        // which outlives the call. The result is FALSE when `visit` stops early, so it is not
        // an error indicator here.
        unsafe { EnumWindows(Some(visit), std::ptr::from_mut(&mut search) as LPARAM) };
        if search.found.is_some() {
            return search.found;
        }
        let now = Instant::now();
        if now >= deadline {
            return None;
        }
        std::thread::sleep(POLL.min(deadline - now));
    }
}

/// The title bar text of `hwnd` (empty if it is not a window). Read-only, so no owner check.
#[must_use]
pub fn window_text(hwnd: isize) -> String {
    let mut buf = [0u16; 1024];
    // SAFETY: the buffer pointer and its length (in characters) match; an invalid handle only
    // makes the call return 0.
    let n = unsafe { GetWindowTextW(as_hwnd(hwnd), buf.as_mut_ptr(), 1024) };
    let n = usize::try_from(n).unwrap_or(0).min(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

/// The desktop window (owned by the system, never by a test process); for negative tests.
#[must_use]
pub fn desktop_window() -> isize {
    // SAFETY: plain query.
    unsafe { GetDesktopWindow() as isize }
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
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    // SAFETY: plain query of the current keyboard layout.
    let scan = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_VSC) } & 0xFF;
    // Repeat count 1 and the scan code in bits 16-23; key-up also sets bits 30 and 31.
    let down = 1 | (scan << 16);
    let up = down | (0b11 << 30);
    // lParam is the 32-bit pattern sign-extended (bit 31 is set for key-up).
    post(
        hwnd,
        WM_KEYDOWN,
        usize::from(vk),
        isize::try_from(down.cast_signed()).unwrap_or(1),
    )?;
    post(
        hwnd,
        WM_KEYUP,
        usize::from(vk),
        isize::try_from(up.cast_signed()).unwrap_or(-1),
    )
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
const ERROR_INVALID_PARAMETER: u32 = 87;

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

/// The DPI of `hwnd` (96 = 100 %), or 96 if it is not a window. Read-only, so no owner check.
#[must_use]
pub fn window_dpi(hwnd: isize) -> u32 {
    // SAFETY: plain query; an invalid handle makes it return 0.
    match unsafe { GetDpiForWindow(as_hwnd(hwnd)) } {
        0 => 96,
        dpi => dpi,
    }
}

/// The client area size of `hwnd` in physical pixels (after [`init_dpi_awareness`]). Read-only,
/// but checks the owner like the posts do.
///
/// # Errors
/// As [`post_char`]; [`PlatformError::Win32`] if the rectangle cannot be read.
pub fn client_size(hwnd: isize, owner_pid: u32) -> Result<(i32, i32), PlatformError> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;

    let hwnd = ensure_owned(hwnd, owner_pid)?;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: valid out pointer; the window was just checked.
    if unsafe { GetClientRect(hwnd, &raw mut rect) } == 0 {
        return Err(last_error("GetClientRect"));
    }
    Ok((rect.right - rect.left, rect.bottom - rect.top))
}

/// The screen point of the client point `p` of `hwnd` (physical pixels only after
/// [`init_dpi_awareness`]). Read-only, but checks the owner like the posts do.
///
/// # Errors
/// As [`post_char`]; [`PlatformError::Win32`] if the point cannot be mapped.
pub fn client_to_screen(
    hwnd: isize,
    owner_pid: u32,
    p: (i32, i32),
) -> Result<(i32, i32), PlatformError> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    let mut point = POINT { x: p.0, y: p.1 };
    // SAFETY: valid in/out pointer that outlives the call; the window was just checked.
    if unsafe { ClientToScreen(hwnd, &raw mut point) } == 0 {
        return Err(last_error("ClientToScreen"));
    }
    Ok((point.x, point.y))
}

/// The answer of `hwnd` to `WM_NCHITTEST` at the screen point `p` (an `HT*` code; `p` in
/// physical pixels after [`init_dpi_awareness`]). The message is sent (it changes no state)
/// with a timeout, so a hung app cannot block the test; the owner is checked first.
///
/// # Errors
/// As [`post_char`]; [`PlatformError::Win32`] if the send fails or times out.
pub fn nc_hit_test(hwnd: isize, owner_pid: u32, p: (i32, i32)) -> Result<u32, PlatformError> {
    use windows_sys::Win32::UI::WindowsAndMessaging::WM_NCHITTEST;
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    let (Ok(x), Ok(y)) = (i16::try_from(p.0), i16::try_from(p.1)) else {
        return Err(PlatformError::Win32 {
            call: "nc_hit_test",
            code: ERROR_INVALID_PARAMETER,
        });
    };
    let bits = u32::from(x.cast_unsigned()) | (u32::from(y.cast_unsigned()) << 16);
    let mut result = 0usize;
    // SAFETY: `result` outlives the call; the message carries no pointers.
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_NCHITTEST,
            0,
            isize::try_from(bits.cast_signed()).unwrap_or(0),
            SMTO_ABORTIFHUNG,
            2000,
            &raw mut result,
        )
    };
    if sent == 0 {
        return Err(last_error("SendMessageTimeoutW"));
    }
    Ok(u32::try_from(result).unwrap_or(0))
}

/// Whether `hwnd` has an icon: `WM_GETICON` (big only: the small kind returns a system icon
/// when the app set none) or the class icon. Read-only, but checks the owner like the posts do.
/// The message is sent with a timeout so a hung app cannot block the test.
///
/// # Errors
/// As [`post_char`].
pub fn window_icon(hwnd: isize, owner_pid: u32) -> Result<bool, PlatformError> {
    let hwnd = ensure_owned(hwnd, owner_pid)?;
    let mut icon = 0usize;
    // SAFETY: `icon` outlives the call; the message carries no other pointers.
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            ICON_BIG as usize,
            0,
            SMTO_ABORTIFHUNG,
            2000,
            &raw mut icon,
        )
    };
    if sent != 0 && icon != 0 {
        return Ok(true);
    }
    // SAFETY: plain query on a window handle; an invalid one makes it return 0.
    Ok(unsafe { GetClassLongPtrW(hwnd, GCLP_HICON) } != 0)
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

/// A process found by [`child_processes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildProcess {
    pub pid: u32,
    /// File name of the executable (no directory).
    pub exe: String,
}

/// The processes whose parent is `parent_pid` (a Toolhelp snapshot).
///
/// # Errors
/// [`PlatformError::Win32`] if the snapshot cannot be taken.
pub fn child_processes(parent_pid: u32) -> Result<Vec<ChildProcess>, PlatformError> {
    // SAFETY: plain call; the returned handle is closed below on every path.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snapshot == INVALID_HANDLE_VALUE {
        return Err(last_error("CreateToolhelp32Snapshot"));
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(u32::MAX),
        ..PROCESSENTRY32W::default()
    };
    let mut children = Vec::new();
    // SAFETY: `snapshot` is a valid process snapshot and `entry` a live PROCESSENTRY32W whose
    // dwSize is set, as both calls require.
    let mut more = unsafe { Process32FirstW(snapshot, &raw mut entry) } != 0;
    while more {
        if entry.th32ParentProcessID == parent_pid {
            let len = entry
                .szExeFile
                .iter()
                .position(|&u| u == 0)
                .unwrap_or(entry.szExeFile.len());
            children.push(ChildProcess {
                pid: entry.th32ProcessID,
                exe: OsString::from_wide(&entry.szExeFile[..len])
                    .to_string_lossy()
                    .into_owned(),
            });
        }
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot, &raw mut entry) } != 0;
    }
    // SAFETY: the snapshot handle is owned here and closed once.
    unsafe { CloseHandle(snapshot) };
    Ok(children)
}

/// An open handle to a process, so that waiting for its exit cannot be confused by a reused pid.
#[derive(Debug)]
pub struct WatchedProcess {
    handle: HANDLE,
}

impl WatchedProcess {
    /// Opens process `pid` for waiting.
    ///
    /// # Errors
    /// [`PlatformError::Win32`] if the process does not exist (any more) or cannot be opened.
    pub fn open(pid: u32) -> Result<WatchedProcess, PlatformError> {
        // SAFETY: plain call; the handle is owned by the returned value.
        let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            return Err(last_error("OpenProcess"));
        }
        Ok(WatchedProcess { handle })
    }

    /// Whether the process has exited, waiting up to `timeout`.
    #[must_use]
    pub fn wait_exit(&self, timeout: Duration) -> bool {
        let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
        // SAFETY: a live process handle opened with SYNCHRONIZE.
        unsafe { WaitForSingleObject(self.handle, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for WatchedProcess {
    fn drop(&mut self) {
        // SAFETY: the handle was opened in `open` and is closed exactly once.
        unsafe { CloseHandle(self.handle) };
    }
}

/// The GUI mitigations (see `dolf_platform::harden_gui_process`) in effect for a process.
// One flag per policy bit, as reported by the system.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GuiMitigations {
    pub no_remote_images: bool,
    pub no_low_mandatory_label_images: bool,
    pub prefer_system32_images: bool,
    /// Both `RaiseExceptionOnInvalidHandleReference` and `HandleExceptionsPermanentlyEnabled`.
    pub strict_handle_checks: bool,
    /// `DisableExtensionPoints`: no `AppInit` DLLs, global window hooks, Winsock LSPs or legacy
    /// IMEs are loaded.
    pub extension_points_disabled: bool,
}

fn policy_flags<T: Copy>(
    process: HANDLE,
    policy: PROCESS_MITIGATION_POLICY,
    value: &mut T,
) -> Result<(), PlatformError> {
    // SAFETY: `value` is a live, writable policy struct matching `policy` (callers pair them),
    // and the length is its exact size.
    let ok = unsafe {
        GetProcessMitigationPolicy(
            process,
            policy,
            std::ptr::from_mut(value).cast(),
            size_of::<T>(),
        )
    };
    if ok == 0 {
        return Err(last_error("GetProcessMitigationPolicy"));
    }
    Ok(())
}

/// Reads the image-load, strict-handle-check and extension-point policies of process `pid`.
///
/// # Errors
/// [`PlatformError::Win32`] if the process cannot be opened or queried.
pub fn process_mitigations(pid: u32) -> Result<GuiMitigations, PlatformError> {
    // SAFETY: plain call; the handle is closed below on every path.
    let process = unsafe { OpenProcess(PROCESS_QUERY_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(last_error("OpenProcess"));
    }
    let mut image = PROCESS_MITIGATION_IMAGE_LOAD_POLICY::default();
    let mut handles = PROCESS_MITIGATION_STRICT_HANDLE_CHECK_POLICY::default();
    let mut extensions = PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY::default();
    let result = policy_flags(process, ProcessImageLoadPolicy, &mut image)
        .and_then(|()| policy_flags(process, ProcessStrictHandleCheckPolicy, &mut handles))
        .and_then(|()| policy_flags(process, ProcessExtensionPointDisablePolicy, &mut extensions));
    // SAFETY: the process handle is owned here and closed once.
    unsafe { CloseHandle(process) };
    result?;
    // SAFETY: every bit pattern of the union is a valid `u32`.
    let (image, handles, extensions) = unsafe {
        (
            image.Anonymous.Flags,
            handles.Anonymous.Flags,
            extensions.Anonymous.Flags,
        )
    };
    Ok(GuiMitigations {
        no_remote_images: image & 0b001 != 0,
        no_low_mandatory_label_images: image & 0b010 != 0,
        prefer_system32_images: image & 0b100 != 0,
        strict_handle_checks: handles & STRICT_HANDLE_FLAGS == STRICT_HANDLE_FLAGS,
        extension_points_disabled: extensions & 0b1 != 0,
    })
}

/// A copy of a window's client area: `width` x `height` pixels, BGRA, top row first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// Captures the client area of `hwnd` with `PrintWindow` (full content, so flip-model swap
/// chains are included). In physical pixels only after [`init_dpi_awareness`]. Read-only, but
/// checked like the posts so that tests only ever look at the window under test.
///
/// # Errors
/// As [`post_char`]; [`PlatformError::Win32`] if a GDI call or `PrintWindow` fails.
pub fn capture_client(hwnd: isize, owner_pid: u32) -> Result<Capture, PlatformError> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
        DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
    };
    use windows_sys::Win32::Storage::Xps::{PW_CLIENTONLY, PrintWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClientRect, PW_RENDERFULLCONTENT};

    let hwnd = ensure_owned(hwnd, owner_pid)?;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: valid out pointer; the window was just checked.
    if unsafe { GetClientRect(hwnd, &raw mut rect) } == 0 {
        return Err(last_error("GetClientRect"));
    }
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    let (Ok(width), Ok(height)) = (u32::try_from(w), u32::try_from(h)) else {
        return Err(PlatformError::Win32 {
            call: "GetClientRect",
            code: 0,
        });
    };
    if width == 0 || height == 0 {
        return Ok(Capture {
            width,
            height,
            bgra: Vec::new(),
        });
    }
    let mut bgra = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: standard GDI capture: every object created here is selected out and deleted (or
    // released) below on every path; `bgra` holds exactly `height` rows of `width` 32-bit pixels,
    // which is what the top-down 32 bpp BITMAPINFO asks GetDIBits to write.
    let ok = unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let mem = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bitmap);
        let printed = PrintWindow(hwnd, mem, PW_CLIENTONLY | PW_RENDERFULLCONTENT) != 0;
        SelectObject(mem, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).unwrap_or(40),
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        let rows = GetDIBits(
            mem,
            bitmap,
            0,
            height,
            bgra.as_mut_ptr().cast(),
            &raw mut info,
            DIB_RGB_COLORS,
        );
        DeleteObject(bitmap);
        DeleteDC(mem);
        ReleaseDC(std::ptr::null_mut(), screen);
        printed && rows == h
    };
    if !ok {
        return Err(last_error("PrintWindow"));
    }
    Ok(Capture {
        width,
        height,
        bgra,
    })
}
