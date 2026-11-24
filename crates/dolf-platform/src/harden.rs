//! Process-wide hardening applied at startup.

use crate::PlatformError;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::Memory::{HeapEnableTerminationOnCorruption, HeapSetInformation};

/// Restricts DLL search to System32 and terminates the process on heap corruption. Idempotent.
///
/// # Errors
/// Returns [`PlatformError::Win32`] naming the failing call.
pub fn harden_process() -> Result<(), PlatformError> {
    // SAFETY: SetDefaultDllDirectories takes only a flag value and no pointers; it only
    // changes process-global DLL search state and is safe to call repeatedly.
    if unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) } == 0 {
        // SAFETY: GetLastError has no preconditions; it reads the calling thread's error slot.
        let code = unsafe { GetLastError() };
        return Err(PlatformError::Win32 {
            call: "SetDefaultDllDirectories",
            code,
        });
    }
    // SAFETY: a NULL heap handle selects the process-wide setting; for
    // HeapEnableTerminationOnCorruption the information pointer must be NULL and the
    // length 0, which is exactly what is passed.
    let ok = unsafe {
        HeapSetInformation(
            std::ptr::null_mut(),
            HeapEnableTerminationOnCorruption,
            std::ptr::null(),
            0,
        )
    };
    if ok == 0 {
        // SAFETY: GetLastError has no preconditions.
        let code = unsafe { GetLastError() };
        return Err(PlatformError::Win32 {
            call: "HeapSetInformation",
            code,
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harden_process_succeeds_twice() {
        harden_process().unwrap();
        harden_process().unwrap();
    }
}
