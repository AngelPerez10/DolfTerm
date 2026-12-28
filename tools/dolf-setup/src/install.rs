//! Installing and removing the program, for this user alone (S32).

use std::fs;
use std::io;
use std::path::Path;

use dolf_window::{WindowError, create_shortcut};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::files::{is_running, remove, remove_empty, replace, sweep};
use crate::places::Places;

/// What this installer carries.
#[derive(Clone, Copy)]
pub(crate) struct Carried<'a> {
    pub(crate) version: &'a str,
    pub(crate) program: &'a [u8],
    /// The licences of the dependencies.
    pub(crate) notices: &'a [u8],
}

/// Why it could not be done.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SetupError {
    #[error("This installer has no program inside: build it with `cargo xtask dist`.")]
    Empty,
    #[error("DolfTerm is open. Close it and try again.")]
    Running,
    #[error("Cannot write {what}: {source}")]
    Write {
        what: &'static str,
        source: io::Error,
    },
    #[error("Cannot remove {what}: {source}")]
    Remove {
        what: &'static str,
        source: io::Error,
    },
    #[error("Cannot create the shortcut of the Start menu: {0}")]
    Shortcut(#[from] WindowError),
}

fn writing(what: &'static str) -> impl FnOnce(io::Error) -> SetupError {
    move |source| SetupError::Write { what, source }
}

fn removing(what: &'static str) -> impl FnOnce(io::Error) -> SetupError {
    move |source| SetupError::Remove { what, source }
}

/// Installs what is `carried`, or updates what is there. `own` is this installer, which stays as
/// the uninstaller.
pub(crate) fn install(places: &Places, carried: Carried<'_>, own: &Path) -> Result<(), SetupError> {
    if carried.program.is_empty() {
        return Err(SetupError::Empty);
    }
    fs::create_dir_all(&places.app).map_err(writing("the folder of DolfTerm"))?;
    let program = places.program();
    sweep(&program);
    replace(&program, carried.program).map_err(writing("dolfterm.exe"))?;
    replace(&places.notices(), carried.notices).map_err(writing("THIRD-PARTY.txt"))?;
    let own = fs::read(own).map_err(writing("uninstall.exe"))?;
    sweep(&places.uninstaller());
    replace(&places.uninstaller(), &own).map_err(writing("uninstall.exe"))?;
    create_shortcut(&places.shortcut, &program, "Terminal for coding agents")?;
    let size = carried.program.len() + carried.notices.len() + own.len();
    register(places, carried.version, size).map_err(writing("the entry of Settings"))
}

/// Tells Windows that the program is installed, for the list of Settings > Apps.
fn register(places: &Places, version: &str, size: usize) -> io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&places.key)?;
    let uninstall = format!("\"{}\" --uninstall", places.uninstaller().display());
    key.set_value("DisplayName", &"DolfTerm")?;
    key.set_value("DisplayVersion", &version)?;
    key.set_value("Publisher", &"DolfTerm")?;
    key.set_value("DisplayIcon", &places.program().as_os_str())?;
    key.set_value("InstallLocation", &places.app.as_os_str())?;
    key.set_value("QuietUninstallString", &format!("{uninstall} --quiet"))?;
    key.set_value("UninstallString", &uninstall)?;
    let kib = u32::try_from(size / 1024).unwrap_or(u32::MAX);
    key.set_value("EstimatedSize", &kib)?;
    key.set_value("NoModify", &1u32)?;
    key.set_value("NoRepair", &1u32)
}

/// Removes what [`install`] wrote and nothing else: a file that the user left in the folder stays,
/// and so do the settings and the data. `own` is the program that runs now.
pub(crate) fn uninstall(places: &Places, own: &Path) -> Result<(), SetupError> {
    let program = places.program();
    if is_running(&program) {
        return Err(SetupError::Running);
    }
    remove(&places.shortcut).map_err(removing("the shortcut of the Start menu"))?;
    remove(&program).map_err(removing("dolfterm.exe"))?;
    sweep(&program);
    remove(&places.notices()).map_err(removing("THIRD-PARTY.txt"))?;
    let uninstaller = places.uninstaller();
    if is_same(own, &uninstaller) {
        // A program that runs cannot be removed, but it can be moved. Windows cleans that folder.
        let name = format!("dolfterm-uninstall-{}.exe", std::process::id());
        let _ = fs::rename(&uninstaller, std::env::temp_dir().join(name));
    } else {
        remove(&uninstaller).map_err(removing("uninstall.exe"))?;
    }
    sweep(&uninstaller);
    remove_empty(&places.app);
    match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&places.key) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => {
            Err(removing("the entry of Settings")(err))
        }
        _ => Ok(()),
    }
}

/// Whether both are the same file, however each is written.
fn is_same(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
mod tests;
