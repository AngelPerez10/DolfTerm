//! Shortcuts (`.lnk`) to a program.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{Interface, PCWSTR};

use crate::WindowError;
use crate::folder_picker::ComScope;
use crate::window::wide_until_nul;

/// Writes the shortcut `link` to the program `target`, over the one there if any. `description` is
/// its tooltip. The icon is the program's.
///
/// # Errors
/// Fails if the shell does not create or save it, as when the folder does not exist.
pub fn create_shortcut(link: &Path, target: &Path, description: &str) -> Result<(), WindowError> {
    save(link, target, description).map_err(|err| WindowError::win32("IShellLinkW", &err))
}

fn wide(path: &Path) -> Vec<u16> {
    let units = path.as_os_str().encode_wide().take_while(|&c| c != 0);
    units.chain([0]).collect()
}

fn save(link: &Path, target: &Path, description: &str) -> windows::core::Result<()> {
    // Declared first, so it is dropped last: after every COM object below.
    let _com = ComScope::enter()?;
    let (link, target) = (wide(link), wide(target));
    let description = wide_until_nul(description);
    // SAFETY: COM is initialised by `_com` on this thread; the CLSID is the shell's shortcut.
    let shortcut: IShellLinkW =
        unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)? };
    // SAFETY: plain calls on the live object; the strings are NUL-terminated and outlive them.
    unsafe {
        shortcut.SetPath(PCWSTR(target.as_ptr()))?;
        shortcut.SetDescription(PCWSTR(description.as_ptr()))?;
    }
    let file: IPersistFile = shortcut.cast()?;
    // SAFETY: as above.
    unsafe { file.Save(PCWSTR(link.as_ptr()), true) }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Com::STGM_READ;

    use super::*;

    /// The program the shortcut `link` says.
    fn target_of(link: &Path) -> String {
        let _com = ComScope::enter().unwrap();
        // SAFETY: COM is initialised by `_com` on this thread.
        let shortcut: IShellLinkW =
            unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.unwrap();
        let file: IPersistFile = shortcut.cast().unwrap();
        let mut path = [0u16; 512];
        // SAFETY: the path is NUL-terminated and `path` is a valid buffer of its own length.
        unsafe {
            file.Load(PCWSTR(wide(link).as_ptr()), STGM_READ).unwrap();
            shortcut
                .GetPath(&mut path, std::ptr::null_mut(), 0)
                .unwrap();
        }
        let end = path.iter().position(|&c| c == 0).unwrap();
        String::from_utf16(&path[..end]).unwrap()
    }

    #[test]
    fn a_shortcut_says_its_program_and_is_replaced() {
        let dir = std::env::temp_dir().join(format!("dolf-shortcut-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("ñandú 日本.lnk");
        for name in ["first.exe", "año 2.exe"] {
            let program = dir.join(name);
            std::fs::write(&program, []).unwrap();
            create_shortcut(&link, &program, "A program").unwrap();
            assert!(target_of(&link).ends_with(name), "{}", target_of(&link));
        }
        let nowhere = dir.join("missing").join("x.lnk");
        assert!(create_shortcut(&nowhere, &link, "").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
