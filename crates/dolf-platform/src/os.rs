//! Windows version gate: `DolfTerm` requires Windows 11 22H2 or later.

use crate::PlatformError;
use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;

/// Minimum supported Windows build (Windows 11 22H2).
pub const MIN_WINDOWS_BUILD: u32 = 22_621;

pub(crate) fn is_supported(major: u32, build: u32) -> bool {
    major > 10 || (major == 10 && build >= MIN_WINDOWS_BUILD)
}

fn version() -> (u32, u32) {
    // SAFETY: OSVERSIONINFOW is plain data for which all-zero is a valid value.
    let mut info: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    // The struct size is a small compile-time constant; the cast cannot truncate.
    #[allow(clippy::cast_possible_truncation)]
    {
        info.dwOSVersionInfoSize = size_of::<OSVERSIONINFOW>() as u32;
    }
    // SAFETY: `info` is a valid, exclusively borrowed OSVERSIONINFOW with
    // dwOSVersionInfoSize set, as RtlGetVersion requires; it only writes within the struct.
    let status = unsafe { RtlGetVersion(&raw mut info) };
    if status == 0 {
        (info.dwMajorVersion, info.dwBuildNumber)
    } else {
        (0, 0)
    }
}

/// Build number of the running Windows (via `RtlGetVersion`, which is not subject to
/// compatibility shims); 0 if it cannot be determined.
#[must_use]
pub fn windows_build() -> u32 {
    version().1
}

/// Fails with [`PlatformError::UnsupportedOs`] when the OS is older than Windows 11 22H2.
///
/// # Errors
/// Returns [`PlatformError::UnsupportedOs`] with the detected build when unsupported.
pub fn check_supported_os() -> Result<(), PlatformError> {
    let (major, build) = version();
    if is_supported(major, build) {
        Ok(())
    } else {
        Err(PlatformError::UnsupportedOs { build })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_machine_is_supported_windows_11() {
        assert!(windows_build() >= MIN_WINDOWS_BUILD);
        check_supported_os().unwrap();
    }

    #[test]
    fn build_check_boundary() {
        assert!(is_supported(10, 22_621));
        assert!(!is_supported(10, 22_620));
        assert!(!is_supported(10, 19_045));
        assert!(!is_supported(6, 30_000));
        assert!(is_supported(11, 0));
    }
}
