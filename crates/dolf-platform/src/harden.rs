//! Process-wide hardening applied at startup.

use crate::PlatformError;
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows_sys::Win32::System::Memory::{HeapEnableTerminationOnCorruption, HeapSetInformation};
use windows_sys::Win32::System::SystemServices::{
    PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY, PROCESS_MITIGATION_IMAGE_LOAD_POLICY,
    PROCESS_MITIGATION_STRICT_HANDLE_CHECK_POLICY,
};
use windows_sys::Win32::System::Threading::{
    PROCESS_MITIGATION_POLICY, ProcessExtensionPointDisablePolicy, ProcessImageLoadPolicy,
    ProcessStrictHandleCheckPolicy, SetProcessMitigationPolicy,
};

/// `PROCESS_MITIGATION_IMAGE_LOAD_POLICY` bits: `NoRemoteImages`, `NoLowMandatoryLabelImages`
/// and `PreferSystem32Images`.
pub(crate) const IMAGE_LOAD_FLAGS: u32 = 0b111;
/// `PROCESS_MITIGATION_STRICT_HANDLE_CHECK_POLICY` bits: `RaiseExceptionOnInvalidHandleReference`
/// and `HandleExceptionsPermanentlyEnabled`.
pub(crate) const STRICT_HANDLE_FLAGS: u32 = 0b11;
/// `PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY` bit: `DisableExtensionPoints`.
pub(crate) const EXTENSION_POINT_FLAGS: u32 = 0b1;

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

/// Mitigations for the GUI process (security rule S2), applied right after [`harden_process`]:
///
/// - image loads: no images from remote (UNC) shares, none with a low mandatory label, and
///   System32 is searched before the application directory;
/// - strict handle checks: using an invalid handle raises an exception instead of failing quietly;
/// - extension points disabled (security rule S14): no `AppInit` DLLs, global window hooks,
///   Winsock LSPs or legacy (non-TSF) IMEs are loaded into the process. The Windows 11 IMEs are
///   TSF and keep working.
///
/// Arbitrary code guard is deliberately not applied (some GPU drivers generate code).
/// Idempotent.
///
/// # Errors
/// Returns [`PlatformError::Win32`] naming the first policy whose `SetProcessMitigationPolicy`
/// failed; the other policies are applied anyway.
pub fn harden_gui_process() -> Result<(), PlatformError> {
    apply_gui_policies(set_gui_policy)
}

/// A mitigation policy that [`harden_gui_process`] applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuiPolicy {
    ImageLoad,
    StrictHandleCheck,
    ExtensionPointDisable,
}

/// Applies every GUI policy through `set`, also after one fails (each is independent), and
/// returns the first error.
fn apply_gui_policies(
    mut set: impl FnMut(GuiPolicy) -> Result<(), PlatformError>,
) -> Result<(), PlatformError> {
    let image = set(GuiPolicy::ImageLoad);
    let handles = set(GuiPolicy::StrictHandleCheck);
    let extensions = set(GuiPolicy::ExtensionPointDisable);
    image.and(handles).and(extensions)
}

fn set_gui_policy(policy: GuiPolicy) -> Result<(), PlatformError> {
    match policy {
        GuiPolicy::ImageLoad => set_image_load_policy(),
        GuiPolicy::StrictHandleCheck => set_strict_handle_policy(),
        GuiPolicy::ExtensionPointDisable => set_extension_point_policy(),
    }
}

fn set_extension_point_policy() -> Result<(), PlatformError> {
    let extensions = PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY {
        Anonymous:
            windows_sys::Win32::System::SystemServices::PROCESS_MITIGATION_EXTENSION_POINT_DISABLE_POLICY_0 {
                Flags: EXTENSION_POINT_FLAGS,
            },
    };
    set_policy(
        ProcessExtensionPointDisablePolicy,
        &extensions,
        "SetProcessMitigationPolicy(ExtensionPointDisable)",
    )
}

fn set_image_load_policy() -> Result<(), PlatformError> {
    let image = PROCESS_MITIGATION_IMAGE_LOAD_POLICY {
        Anonymous:
            windows_sys::Win32::System::SystemServices::PROCESS_MITIGATION_IMAGE_LOAD_POLICY_0 {
                Flags: IMAGE_LOAD_FLAGS,
            },
    };
    set_policy(
        ProcessImageLoadPolicy,
        &image,
        "SetProcessMitigationPolicy(ImageLoad)",
    )
}

fn set_strict_handle_policy() -> Result<(), PlatformError> {
    let handles = PROCESS_MITIGATION_STRICT_HANDLE_CHECK_POLICY {
        Anonymous:
            windows_sys::Win32::System::SystemServices::PROCESS_MITIGATION_STRICT_HANDLE_CHECK_POLICY_0 {
                Flags: STRICT_HANDLE_FLAGS,
            },
    };
    set_policy(
        ProcessStrictHandleCheckPolicy,
        &handles,
        "SetProcessMitigationPolicy(StrictHandleCheck)",
    )
}

fn set_policy<T>(
    policy: PROCESS_MITIGATION_POLICY,
    value: &T,
    call: &'static str,
) -> Result<(), PlatformError> {
    // SAFETY: `value` is the live policy struct that matches `policy` (both callers pair them),
    // and the length is its exact size; the call only reads it.
    let ok = unsafe {
        SetProcessMitigationPolicy(policy, std::ptr::from_ref(value).cast(), size_of::<T>())
    };
    if ok == 0 {
        // SAFETY: GetLastError has no preconditions.
        let code = unsafe { GetLastError() };
        return Err(PlatformError::Win32 { call, code });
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

    #[test]
    fn gui_policies_are_all_applied_and_the_first_error_is_returned() {
        let fail = |call| PlatformError::Win32 { call, code: 5 };
        let mut applied = Vec::new();
        let result = apply_gui_policies(|policy| {
            applied.push(policy);
            match policy {
                GuiPolicy::ImageLoad => Err(fail("image")),
                GuiPolicy::StrictHandleCheck => Err(fail("handles")),
                GuiPolicy::ExtensionPointDisable => Err(fail("extensions")),
            }
        });
        assert_eq!(
            applied,
            [
                GuiPolicy::ImageLoad,
                GuiPolicy::StrictHandleCheck,
                GuiPolicy::ExtensionPointDisable
            ],
            "a failed policy must not keep the next one from being applied"
        );
        assert!(
            matches!(result, Err(PlatformError::Win32 { call: "image", .. })),
            "{result:?}"
        );

        let mut applied = Vec::new();
        let result = apply_gui_policies(|policy| {
            applied.push(policy);
            match policy {
                GuiPolicy::ImageLoad | GuiPolicy::ExtensionPointDisable => Ok(()),
                GuiPolicy::StrictHandleCheck => Err(fail("handles")),
            }
        });
        assert_eq!(applied.len(), 3);
        assert!(
            matches!(
                result,
                Err(PlatformError::Win32 {
                    call: "handles",
                    ..
                })
            ),
            "{result:?}"
        );
        let result = apply_gui_policies(|policy| match policy {
            GuiPolicy::ExtensionPointDisable => Err(fail("extensions")),
            _ => Ok(()),
        });
        assert!(
            matches!(
                result,
                Err(PlatformError::Win32 {
                    call: "extensions",
                    ..
                })
            ),
            "{result:?}"
        );
        assert!(apply_gui_policies(|_| Ok(())).is_ok());
    }
}
