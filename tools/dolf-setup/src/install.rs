//! Installing and removing the program, for this user alone (S32).

use std::fs::{self, File};
use std::io;
use std::path::Path;

use dolf_window::{WindowError, create_shortcut};
use winreg::RegKey;
use winreg::enums::HKEY_CURRENT_USER;

use crate::files::{
    is_in_use, is_running, is_same, lock, move_away, remove, remove_empty, replace_all,
    replaced_copies, sweep, sweep_away,
};
use crate::places::{NOTICES, PROGRAM, Places, UNINSTALLER};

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
    #[error("DolfTerm is being installed or removed already.")]
    Busy,
    #[error("Cannot read this installer: {0}")]
    Read(io::Error),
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

/// Makes this the only installer at work, until what it returns is dropped.
fn begin(places: &Places) -> Result<File, SetupError> {
    let ready = places.programs().map_or(Ok(()), fs::create_dir_all);
    let lock = ready.and_then(|()| lock(&places.lock()));
    lock.map_err(|err| match err {
        err if is_in_use(&err) => SetupError::Busy,
        err => writing("the folder of programs")(err),
    })
}

/// Installs what is `carried`, or updates what is there. `own` is this installer, which stays as
/// the uninstaller.
pub(crate) fn install(places: &Places, carried: Carried<'_>, own: &Path) -> Result<(), SetupError> {
    if carried.program.is_empty() {
        return Err(SetupError::Empty);
    }
    let own = fs::read(own).map_err(SetupError::Read)?;
    let _lock = begin(places)?;
    fs::create_dir_all(&places.app).map_err(writing("the folder of DolfTerm"))?;
    let files = [
        (PROGRAM, carried.program),
        (NOTICES, carried.notices),
        (UNINSTALLER, &own),
    ];
    if let Err((what, source)) = replace_all(&places.app, &files) {
        remove_empty(&places.app);
        return Err(SetupError::Write { what, source });
    }
    // Only now: until the new one is there, a copy that an install left half way is the program.
    for (name, _) in files {
        sweep(&places.app, name);
    }
    sweep_away(&places.away());
    // Before the shortcut: if that fails, there is an entry to remove it all.
    let size = files.iter().map(|(_, content)| content.len()).sum();
    register(places, carried.version, size).map_err(writing("the entry of Settings"))?;
    let comment = "Terminal for coding agents";
    Ok(create_shortcut(
        &places.shortcut,
        &places.program(),
        comment,
    )?)
}

/// The version that is installed, if any.
pub(crate) fn installed(places: &Places) -> Option<String> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(&places.key);
    let version = key.and_then(|key| key.get_value("DisplayVersion")).ok()?;
    places.program().is_file().then_some(version)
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
    let _lock = begin(places)?;
    let program = places.program();
    // An update with the program open leaves that copy running with another name.
    let copies = replaced_copies(&places.app, PROGRAM);
    if is_running(&program) || copies.iter().any(|copy| is_running(copy)) {
        return Err(SetupError::Running);
    }
    remove(&places.shortcut).map_err(removing("the shortcut of the Start menu"))?;
    remove(&program).map_err(removing(PROGRAM))?;
    remove(&places.app.join(NOTICES)).map_err(removing(NOTICES))?;
    sweep_away(&places.away());
    let uninstaller = places.uninstaller();
    let removed = if is_same(own, &uninstaller) {
        move_away(&uninstaller, &places.away())
    } else {
        remove(&uninstaller)
    };
    removed.map_err(removing(UNINSTALLER))?;
    for name in [PROGRAM, NOTICES, UNINSTALLER] {
        sweep(&places.app, name);
    }
    remove_empty(&places.app);
    match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&places.key) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => {
            Err(removing("the entry of Settings")(err))
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests;
