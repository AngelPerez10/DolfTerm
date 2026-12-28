//! Native folder picker ([`Window::pick_folder`]).

use std::ffi::{OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{HWND, RPC_E_CHANGED_MODE};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
    IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
};
use windows::core::PCWSTR;

use crate::Window;

/// Keeps COM initialised on this thread while its objects live.
pub(crate) struct ComScope {
    uninit: bool,
}

impl ComScope {
    pub(crate) fn enter() -> windows::core::Result<ComScope> {
        // SAFETY: no reserved pointer; balanced by `CoUninitialize` in `Drop` when it succeeds.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == RPC_E_CHANGED_MODE {
            // The thread is already in another apartment: COM is usable and not ours to undo.
            return Ok(ComScope { uninit: false });
        }
        hr.ok()?;
        // S_FALSE (already initialised in this mode) also needs the balancing call.
        Ok(ComScope { uninit: true })
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.uninit {
            // SAFETY: balances the successful `CoInitializeEx` of `enter` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

impl Window {
    /// Opens the native folder picker owned by this window, starting in `initial` when given.
    /// Returns the chosen folder only if it is an absolute drive-letter path; cancelling or any
    /// failure gives `None` (only the HRESULT is logged, never a path).
    ///
    /// Must be called on an STA thread (the UI thread); an MTA thread is unsupported and gives
    /// `None`. Mapped network drive letters pass the drive-letter check. Window events raised
    /// while the dialog is open are queued and delivered after it returns. `initial` is used
    /// only if it is a drive-letter path.
    ///
    /// Blocks in the dialog's modal loop; call it from [`crate::App::event`] like
    /// [`Window::confirm`].
    #[must_use]
    pub fn pick_folder(&self, initial: Option<&Path>) -> Option<PathBuf> {
        let owner = HWND(self.hwnd() as *mut c_void);
        match pick(owner, initial) {
            Ok(path) => path,
            Err(e) => {
                tracing::debug!(hresult = e.code().0, "folder picker ended without a folder");
                None
            }
        }
    }
}

fn pick(owner: HWND, initial: Option<&Path>) -> windows::core::Result<Option<PathBuf>> {
    // Declared first, so it is dropped last: after every COM object below.
    let _com = ComScope::enter()?;
    // SAFETY: COM is initialised by `_com` on this thread; the CLSID is the file open dialog.
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)? };
    // SAFETY: plain calls on the live dialog object.
    unsafe {
        let options = dialog.GetOptions()?;
        dialog.SetOptions(
            options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR,
        )?;
    }
    // A non-drive-letter start folder (UNC, device, relative) is ignored: default folder.
    let initial =
        initial.filter(|d| is_drive_path(&d.as_os_str().encode_wide().collect::<Vec<_>>()));
    if let Some(dir) = initial {
        let mut wide: Vec<u16> = dir
            .as_os_str()
            .encode_wide()
            .take_while(|&c| c != 0)
            .collect();
        wide.push(0);
        // SAFETY: `wide` is NUL-terminated and outlives the call; a bad folder only fails it.
        let item: windows::core::Result<IShellItem> =
            unsafe { SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None) };
        if let Ok(item) = item {
            // SAFETY: `item` is a live shell item; failure just keeps the default folder.
            let _ = unsafe { dialog.SetFolder(&item) };
        }
    }
    // SAFETY: `owner` is this thread's window handle; the call runs the modal loop. Cancelling
    // returns an error (ERROR_CANCELLED), which the caller maps to `None`.
    unsafe { dialog.Show(Some(owner))? };
    // SAFETY: the dialog was accepted, so a result exists.
    let item = unsafe { dialog.GetResult()? };
    // SAFETY: `item` is live; the returned buffer is owned by us and freed below.
    let name = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH)? };
    // SAFETY: `name` is a NUL-terminated CoTaskMem string from the call above.
    let path = filesys_path(unsafe { name.as_wide() });
    // SAFETY: frees the buffer `GetDisplayName` allocated, once, after its last use.
    unsafe { CoTaskMemFree(Some(name.0.cast_const().cast::<c_void>())) };
    Ok(path)
}

/// Converts the `SIGDN_FILESYSPATH` UTF-16 string into a path, or `None` unless it is a plain
/// absolute drive-letter path (`C:\...`). UNC, `\\?\` and `\\.\` paths, rooted-only and
/// relative ones are rejected: the folder is later read by `git::branch_of`, and a UNC path
/// would leak NTLM credentials. A NUL ends the string.
fn filesys_path(wide: &[u16]) -> Option<PathBuf> {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    let wide = &wide[..end];
    if !is_drive_path(wide) {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(wide)))
}

/// `true` only for paths that start with an ASCII drive letter, a colon and a backslash.
fn is_drive_path(wide: &[u16]) -> bool {
    let drive = wide
        .first()
        .and_then(|&c| char::from_u32(c.into()))
        .is_some_and(|c| c.is_ascii_alphabetic());
    drive && wide.get(1) == Some(&u16::from(b':')) && wide.get(2) == Some(&u16::from(b'\\'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    #[test]
    fn folder_picker_never_returns_a_relative_path() {
        for bad in [
            r"",
            r"relative",
            r"sub\dir",
            r".\x",
            r"..\x",
            r"C:",
            r"C:rel",
            r"\rooted",
            r"\\server\share\dir",
            r"\\?\C:\dir",
            r"\\.\pipe\x",
            "//server/share",
            r"1:\dir",
        ] {
            assert_eq!(filesys_path(&w(bad)), None, "{bad:?}");
        }
        assert_eq!(filesys_path(&w(r"C:\")), Some(PathBuf::from(r"C:\")));
        assert_eq!(
            filesys_path(&w(r"d:\Users\me")),
            Some(PathBuf::from(r"d:\Users\me"))
        );
        for bad in [r"\\server\share", r"\\?\C:\d", r"\\.\C:\d", r"rel\dir", ""] {
            assert!(!is_drive_path(&w(bad)), "{bad:?}");
        }
        assert!(is_drive_path(&w(r"C:\x")));
        // A NUL ends the string.
        let mut nul = w(r"C:\a");
        nul.push(0);
        nul.extend(w("junk"));
        assert_eq!(filesys_path(&nul), Some(PathBuf::from(r"C:\a")));
    }
}
