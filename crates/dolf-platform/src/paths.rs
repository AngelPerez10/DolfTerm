//! Per-user paths resolved through known folders (never environment variables).

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_LocalAppData, FOLDERID_Profile, FOLDERID_Programs, FOLDERID_RoamingAppData,
    FOLDERID_UserProgramFiles, SHGetKnownFolderPath,
};
use windows_sys::core::GUID;

fn known_folder(id: &GUID) -> Option<PathBuf> {
    let mut raw: *mut u16 = std::ptr::null_mut();
    // SAFETY: `id` is a valid GUID reference, flags 0 and a NULL token select the current
    // user, and `raw` is a valid out-pointer. On return (success or failure) the shell may
    // have allocated `raw`, which is released below with CoTaskMemFree on every path.
    let hr = unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &raw mut raw) };
    let result = if hr >= 0 && !raw.is_null() {
        // SAFETY: on success `raw` points to a NUL-terminated UTF-16 string, so scanning for
        // the terminator stays within the allocation and the slice covers only initialized data.
        let wide = unsafe {
            let mut len = 0usize;
            while *raw.add(len) != 0 {
                len += 1;
            }
            std::slice::from_raw_parts(raw, len)
        };
        Some(PathBuf::from(OsString::from_wide(wide)))
    } else {
        None
    };
    // SAFETY: `raw` is either NULL (a no-op for CoTaskMemFree) or the buffer allocated by
    // SHGetKnownFolderPath, owned by us and not used after this point.
    unsafe { CoTaskMemFree(raw.cast_const().cast()) };
    result
}

/// `%APPDATA%\DolfTerm\config.toml` resolved via `FOLDERID_RoamingAppData`.
#[must_use]
pub fn config_file() -> Option<PathBuf> {
    known_folder(&FOLDERID_RoamingAppData).map(|p| p.join("DolfTerm").join("config.toml"))
}

/// The user's profile folder (`%USERPROFILE%`) resolved via `FOLDERID_Profile`.
#[must_use]
pub fn home_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_Profile)
}

/// `%LOCALAPPDATA%\DolfTerm\logs` resolved via `FOLDERID_LocalAppData`.
#[must_use]
pub fn log_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_LocalAppData).map(|p| p.join("DolfTerm").join("logs"))
}

/// `%LOCALAPPDATA%\DolfTerm` resolved via `FOLDERID_LocalAppData`. Nothing is created.
#[must_use]
pub fn data_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_LocalAppData).map(|p| p.join("DolfTerm"))
}

/// The folder of the programs installed for this user alone (`%LOCALAPPDATA%\Programs`).
#[must_use]
pub fn user_programs_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_UserProgramFiles)
}

/// The folder of this user's Start menu.
#[must_use]
pub fn start_menu_dir() -> Option<PathBuf> {
    known_folder(&FOLDERID_Programs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dir_is_absolute_under_localappdata() {
        let p = data_dir().unwrap();
        assert!(p.is_absolute());
        assert!(p.ends_with("DolfTerm"));
        assert!(log_dir().unwrap().starts_with(&p));
    }

    #[test]
    fn the_places_of_programs_are_the_users_own() {
        let home = home_dir().unwrap();
        for dir in [user_programs_dir().unwrap(), start_menu_dir().unwrap()] {
            assert!(dir.starts_with(&home), "{}", dir.display());
        }
    }

    #[test]
    fn config_file_is_absolute_under_dolfterm() {
        let p = config_file().unwrap();
        assert!(p.is_absolute());
        assert!(p.ends_with(r"DolfTerm\config.toml"));
    }

    #[test]
    fn home_dir_is_an_existing_absolute_directory() {
        let p = home_dir().unwrap();
        assert!(p.is_absolute());
        assert!(p.is_dir());
    }

    #[test]
    fn log_dir_is_absolute_under_dolfterm() {
        let p = log_dir().unwrap();
        assert!(p.is_absolute());
        assert!(p.ends_with(r"DolfTerm\logs"));
    }
}
