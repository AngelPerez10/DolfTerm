//! Owned handle to a child process: exit wait.

use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, GetLastError, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, INFINITE, TerminateProcess, WaitForSingleObject,
};

use crate::PtyError;

/// Independently owned handle to the process launched in a pseudoconsole.
///
/// Each value owns its own duplicate of the process handle, so it can be moved to another thread
/// (for example a waiter) and outlive the [`Pty`](crate::Pty) it came from.
#[derive(Debug)]
pub struct ProcessHandle(OwnedHandle);

impl ProcessHandle {
    pub(crate) fn new(handle: OwnedHandle) -> ProcessHandle {
        ProcessHandle(handle)
    }

    /// Forcibly ends the process with `exit_code`. Does nothing if it already exited.
    ///
    /// # Errors
    /// [`PtyError::Win32`] if `TerminateProcess` fails for a reason other than the process
    /// having already exited.
    pub fn terminate(&self, exit_code: u32) -> Result<(), PtyError> {
        let handle = self.0.as_raw_handle();
        // SAFETY: `handle` is a valid process handle owned by `self.0` for the whole call; the
        // duplicate keeps PROCESS_TERMINATE (DuplicateHandle with DUPLICATE_SAME_ACCESS from the
        // CreateProcessW handle, which has full access).
        if unsafe { TerminateProcess(handle, exit_code) } != 0 {
            return Ok(());
        }
        let err = last_error("TerminateProcess");
        // Terminating a process that already exited fails with ACCESS_DENIED; treat it as done.
        if matches!(&err, PtyError::Win32 { code, .. } if *code == ERROR_ACCESS_DENIED)
            && self.wait(Some(Duration::ZERO))?.is_some()
        {
            return Ok(());
        }
        Err(err)
    }

    /// Waits for the process to exit and returns its exit code, or `None` if `timeout` elapses
    /// first. `None` as timeout waits without limit; `Some(Duration::ZERO)` only polls.
    ///
    /// # Errors
    /// [`PtyError::Win32`] if the wait or the exit-code query fails.
    pub fn wait(&self, timeout: Option<Duration>) -> Result<Option<u32>, PtyError> {
        let millis = timeout_millis(timeout);
        let handle = self.0.as_raw_handle();
        // SAFETY: `handle` is a valid process handle owned by `self.0` for the whole call (it is
        // borrowed, not moved), opened with SYNCHRONIZE access by CreateProcessW/DuplicateHandle.
        match unsafe { WaitForSingleObject(handle, millis) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => return Ok(None),
            WAIT_FAILED => return Err(last_error("WaitForSingleObject")),
            other => {
                return Err(PtyError::Win32 {
                    call: "WaitForSingleObject",
                    code: other,
                });
            }
        }
        let mut code = 0u32;
        // SAFETY: `handle` is valid as above (with PROCESS_QUERY_LIMITED_INFORMATION access) and
        // `code` is a live, writable u32 for the duration of the call.
        if unsafe { GetExitCodeProcess(handle, &raw mut code) } == 0 {
            return Err(last_error("GetExitCodeProcess"));
        }
        Ok(Some(code))
    }
}

/// Converts a timeout to `WaitForSingleObject` milliseconds.
fn timeout_millis(timeout: Option<Duration>) -> u32 {
    timeout.map_or(INFINITE, |t| {
        // Round up so a sub-millisecond timeout still waits; never reach INFINITE (u32::MAX),
        // which would mean "wait forever".
        u32::try_from(t.as_nanos().div_ceil(1_000_000))
            .map_or(INFINITE - 1, |ms| ms.min(INFINITE - 1))
    })
}

pub(crate) fn last_error(call: &'static str) -> PtyError {
    // SAFETY: GetLastError has no preconditions; it reads the calling thread's error slot.
    let code = unsafe { GetLastError() };
    PtyError::Win32 { call, code }
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    #[test]
    fn sub_millisecond_timeouts_round_up() {
        assert_eq!(timeout_millis(Some(Duration::from_micros(500))), 1);
        assert_eq!(timeout_millis(Some(Duration::from_nanos(1))), 1);
        assert_eq!(timeout_millis(Some(Duration::ZERO)), 0);
        assert_eq!(timeout_millis(Some(Duration::from_micros(1500))), 2);
    }

    #[test]
    fn huge_timeouts_never_map_to_infinite() {
        assert_eq!(timeout_millis(None), INFINITE);
        assert_eq!(timeout_millis(Some(Duration::MAX)), INFINITE - 1);
        let max = Duration::from_millis(u64::from(u32::MAX));
        assert_eq!(timeout_millis(Some(max)), INFINITE - 1);
    }

    #[test]
    fn sub_millisecond_wait_on_running_process_times_out() {
        let system_root = std::env::var_os("SystemRoot").unwrap();
        let ping = std::path::PathBuf::from(system_root).join(r"System32\ping.exe");
        let mut child = Command::new(ping)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let dup = std::os::windows::io::AsHandle::as_handle(&child)
            .try_clone_to_owned()
            .unwrap();
        let handle = ProcessHandle::new(dup);
        assert_eq!(handle.wait(Some(Duration::from_micros(500))).unwrap(), None);
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
