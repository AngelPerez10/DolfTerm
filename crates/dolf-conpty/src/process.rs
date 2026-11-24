//! Owned handle to a child process: exit wait.

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    DuplicateHandle, ERROR_ACCESS_DENIED, FALSE, GetLastError, HANDLE, WAIT_FAILED, WAIT_OBJECT_0,
    WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetExitCodeProcess, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};

use crate::PtyError;

/// Independently owned handle to the process launched in a pseudoconsole.
///
/// Each value owns its own duplicate of the process handle, so it can be moved to another thread
/// (for example a waiter) and outlive the [`Pty`](crate::Pty) it came from.
#[derive(Debug)]
pub struct ProcessHandle(OwnedHandle);

impl ProcessHandle {
    /// Duplicates `source` into a new handle with only the access this type needs: wait, query
    /// the exit code and terminate.
    pub(crate) fn duplicate_from(source: &OwnedHandle) -> Result<ProcessHandle, PtyError> {
        let mut dup: HANDLE = ptr::null_mut();
        // SAFETY: `source` is a valid handle borrowed for the call; the current-process
        // pseudo-handle is always valid as source and target process; `dup` is a live, writable
        // HANDLE; no inheritance and no DUPLICATE_SAME_ACCESS, so exactly the requested rights
        // (a subset of the source's full access) are granted.
        let ok = unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                source.as_raw_handle(),
                GetCurrentProcess(),
                &raw mut dup,
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                FALSE,
                0,
            )
        };
        if ok == 0 {
            return Err(last_error("DuplicateHandle"));
        }
        // SAFETY: on success `dup` is a new valid handle that nothing else owns.
        Ok(ProcessHandle(unsafe { OwnedHandle::from_raw_handle(dup) }))
    }

    /// Forcibly ends the process with `exit_code`. Does nothing if it already exited.
    ///
    /// # Errors
    /// [`PtyError::Win32`] if `TerminateProcess` fails for a reason other than the process
    /// having already exited.
    pub fn terminate(&self, exit_code: u32) -> Result<(), PtyError> {
        let handle = self.0.as_raw_handle();
        // SAFETY: `handle` is a valid process handle owned by `self.0` for the whole call; it was
        // duplicated with PROCESS_TERMINATE access.
        if unsafe { TerminateProcess(handle, exit_code) } != 0 {
            return Ok(());
        }
        let err = last_error("TerminateProcess");
        // A process that already exited, or is still exiting after an earlier TerminateProcess,
        // rejects the call with ACCESS_DENIED; it counts as done once the process is signaled.
        // The original error is kept if it is not (a wait failure does not replace it).
        if matches!(&err, PtyError::Win32 { code, .. } if *code == ERROR_ACCESS_DENIED)
            && matches!(self.wait(Some(Duration::from_secs(1))), Ok(Some(_)))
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

    /// Kills and reaps the child even if an assertion fails.
    struct KillOnDrop(std::process::Child);

    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn sub_millisecond_wait_on_running_process_times_out() {
        let system_root = std::env::var_os("SystemRoot").unwrap();
        let cmd = std::path::PathBuf::from(system_root).join(r"System32\cmd.exe");
        // `cmd /q /k` with a null stdin would exit at once, so keep stdin open and idle.
        let child = Command::new(cmd)
            .args(["/q", "/k"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let child = KillOnDrop(child);
        let source = std::os::windows::io::AsHandle::as_handle(&child.0)
            .try_clone_to_owned()
            .unwrap();
        let handle = ProcessHandle::duplicate_from(&source).unwrap();
        assert_eq!(handle.wait(Some(Duration::from_micros(500))).unwrap(), None);
    }
}
