//! Child processes and the mitigations a process runs with.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::time::Duration;

use dolf_platform::PlatformError;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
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

use super::last_error;

/// `PROCESS_MITIGATION_STRICT_HANDLE_CHECK_POLICY` bits set by
/// `dolf_platform::harden_gui_process`: `RaiseExceptionOnInvalidHandleReference` and
/// `HandleExceptionsPermanentlyEnabled`.
const STRICT_HANDLE_FLAGS: u32 = 0b11;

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
