//! Owned handle to a child process: exit wait.

use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::time::Duration;

use windows_sys::Win32::Foundation::{GetLastError, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};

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

    /// Waits for the process to exit and returns its exit code, or `None` if `timeout` elapses
    /// first. `None` as timeout waits without limit; `Some(Duration::ZERO)` only polls.
    ///
    /// # Errors
    /// [`PtyError::Win32`] if the wait or the exit-code query fails.
    pub fn wait(&self, timeout: Option<Duration>) -> Result<Option<u32>, PtyError> {
        let millis = timeout.map_or(INFINITE, |t| {
            // Finite timeouts never reach INFINITE (u32::MAX), which would mean "wait forever".
            u32::try_from(t.as_millis()).map_or(INFINITE - 1, |ms| ms.min(INFINITE - 1))
        });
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

pub(crate) fn last_error(call: &'static str) -> PtyError {
    // SAFETY: GetLastError has no preconditions; it reads the calling thread's error slot.
    let code = unsafe { GetLastError() };
    PtyError::Win32 { call, code }
}
