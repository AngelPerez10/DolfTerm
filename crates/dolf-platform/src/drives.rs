//! What kind of drive a path is on.

use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, Prefix};

use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::System::WindowsProgramming::{DRIVE_FIXED, DRIVE_RAMDISK};

use crate::links::volume;

/// Whether `path` starts at the letter of a drive that stays in this computer, or at the id of its
/// volume: not a removable one nor a network one. Mapping a file of a drive that goes away kills
/// the process at the next read of the mapping.
///
/// For Windows an external USB disk is a fixed one. A link on the way to `path` may lead to
/// another drive: [`resolve`](crate::links::resolve) it first.
#[must_use]
pub fn is_fixed(path: &Path) -> bool {
    let root: Vec<u16> = match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0].into()
            }
            _ => match volume(path) {
                Some(root) => root.as_os_str().encode_wide().chain([0]).collect(),
                None => return false,
            },
        },
        _ => return false,
    };
    // SAFETY: `root` is a NUL-terminated UTF-16 string that outlives the call, which only reads it.
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    matches!(kind, DRIVE_FIXED | DRIVE_RAMDISK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_drive_of_this_computer_is_fixed() {
        let system = std::env::var_os("SystemRoot").unwrap();
        assert!(is_fixed(Path::new(&system)));
        for other in [r"\\server\share\x", r"\\.\pipe\x", r"dir\file", ""] {
            assert!(!is_fixed(Path::new(other)), "{other}");
        }
        let missing = r"\\?\Volume{00000000-0000-0000-0000-000000000000}\x";
        assert!(!is_fixed(Path::new(missing)));
    }
}
