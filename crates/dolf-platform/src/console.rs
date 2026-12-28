//! What a process passes on to the console programs it starts.

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;

use crate::PlatformError;

/// Makes `Ctrl+C` work in the programs that this one, a console program, starts from now on.
///
/// Windows passes from parent to child whether `Ctrl+C` is ignored, and some launchers ignore
/// it. `DolfTerm` itself does not need this: it has a window and no console, and its shells were
/// seen to answer to `Ctrl+C` whoever started it.
///
/// # Errors
/// [`PlatformError::Win32`] if Windows refuses.
pub fn accept_ctrl_c() -> Result<(), PlatformError> {
    // SAFETY: without a handler the call only clears a flag of this process.
    if unsafe { SetConsoleCtrlHandler(None, 0) } == 0 {
        // SAFETY: GetLastError has no preconditions; it reads the calling thread's error slot.
        let code = unsafe { GetLastError() };
        return Err(PlatformError::Win32 {
            call: "SetConsoleCtrlHandler",
            code,
        });
    }
    Ok(())
}
