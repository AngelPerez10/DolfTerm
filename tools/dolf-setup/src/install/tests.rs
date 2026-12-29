use std::os::windows::fs::OpenOptionsExt;
use std::path::PathBuf;

use tempfile::TempDir;

use super::*;
use crate::files::tests::run_copy;

/// Places of a test: a folder and a key of its own, removed at the end. Never the user's.
struct Own {
    places: Places,
    dir: TempDir,
}

impl Own {
    fn new() -> Own {
        let dir = tempfile::tempdir().unwrap();
        let places = Places::under(dir.path());
        Own { places, dir }
    }

    /// The installer that runs.
    fn setup(&self) -> PathBuf {
        let setup = self.dir.path().join("setup.exe");
        fs::write(&setup, b"the installer").unwrap();
        setup
    }

    fn key(&self) -> io::Result<RegKey> {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(&self.places.key)
    }

    fn install(&self, version: &str) -> Result<(), SetupError> {
        let carried = Carried {
            version,
            program: version.as_bytes(),
            notices: b"licences",
        };
        install(&self.places, carried, &self.setup())
    }
}

/// The file `path`, open by someone who lets others read it and nothing else.
fn held(path: &Path) -> File {
    let mut options = fs::OpenOptions::new();
    options.read(true).share_mode(1).open(path).unwrap()
}

impl Drop for Own {
    fn drop(&mut self) {
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(&self.places.key);
    }
}

#[test]
fn it_installs_updates_and_leaves_nothing() {
    let own = Own::new();
    let places = &own.places;
    for version in ["1.0.0", "1.1.0"] {
        own.install(version).unwrap();
        assert_eq!(fs::read(places.program()).unwrap(), version.as_bytes());
        assert_eq!(fs::read(places.uninstaller()).unwrap(), b"the installer");
        assert_eq!(fs::read(places.app.join(NOTICES)).unwrap(), b"licences");
        assert!(places.shortcut.is_file());
        let key = own.key().unwrap();
        let text = |name| key.get_value::<String, _>(name).unwrap();
        assert_eq!(text("DisplayVersion"), version);
        let uninstaller = places.uninstaller().display().to_string();
        let quiet = format!("\"{uninstaller}\" --uninstall --quiet");
        assert_eq!(text("QuietUninstallString"), quiet);
    }
    uninstall(places, &own.setup()).unwrap();
    assert!(!places.app.exists());
    assert!(!places.shortcut.exists());
    assert!(own.key().is_err());
    // Again, with nothing there.
    uninstall(places, &own.setup()).unwrap();
}

#[test]
fn a_file_of_the_user_stays() {
    let own = Own::new();
    own.install("1.0.0").unwrap();
    let notes = own.places.app.join("notes.txt");
    fs::write(&notes, b"mine").unwrap();
    uninstall(&own.places, &own.setup()).unwrap();
    assert_eq!(fs::read(&notes).unwrap(), b"mine");
    assert_eq!(fs::read_dir(&own.places.app).unwrap().count(), 1);
}

#[test]
fn an_open_program_is_not_removed_at_all() {
    let own = Own::new();
    own.install("1.0.0").unwrap();
    let mut running = run_copy(&own.places.program());
    let refused = uninstall(&own.places, &own.setup());
    let whole = own.places.shortcut.is_file() && own.key().is_ok();
    running.kill().unwrap();
    running.wait().unwrap();
    assert!(matches!(refused, Err(SetupError::Running)), "{refused:?}");
    assert!(whole, "a part was removed");
    uninstall(&own.places, &own.setup()).unwrap();
    assert!(!own.places.app.exists());
}

/// The program goes on with another name after an update.
#[test]
fn a_program_open_since_before_an_update_is_open() {
    let own = Own::new();
    own.install("1.0.0").unwrap();
    let mut running = run_copy(&own.places.program());
    let updated = own.install("1.1.0");
    let refused = uninstall(&own.places, &own.setup());
    let whole = own.places.program().is_file() && own.key().is_ok();
    running.kill().unwrap();
    running.wait().unwrap();
    updated.unwrap();
    assert!(matches!(refused, Err(SetupError::Running)), "{refused:?}");
    assert!(whole, "a part was removed");
    uninstall(&own.places, &own.setup()).unwrap();
    assert!(!own.places.app.exists());
}

#[test]
fn the_uninstaller_removes_the_folder_it_runs_from() {
    // Also when it cannot go to the folder of temporary files: it may be on another disk.
    for temp in [None, Some("nowhere")] {
        let mut own = Own::new();
        if let Some(temp) = temp {
            own.places.temp.push(temp);
        }
        own.install("1.0.0").unwrap();
        let mut running = run_copy(&own.places.uninstaller());
        // Written in another way.
        let itself = own.places.app.join(r"..\DOLFTERM\Uninstall.exe");
        let removed = uninstall(&own.places, &itself);
        running.kill().unwrap();
        running.wait().unwrap();
        removed.unwrap();
        assert!(!own.places.app.exists());
        assert!(own.key().is_err());
    }
}

#[test]
fn what_cannot_be_removed_is_said_and_can_be_tried_again() {
    let own = Own::new();
    own.install("1.0.0").unwrap();
    let held = held(&own.places.uninstaller());
    let refused = uninstall(&own.places, &own.setup());
    assert!(
        matches!(refused, Err(SetupError::Remove { .. })),
        "{refused:?}"
    );
    assert!(own.key().is_ok(), "nothing is left to try again with");
    drop(held);
    uninstall(&own.places, &own.setup()).unwrap();
    assert!(own.key().is_err() && !own.places.app.exists());
}

/// What a cut left: the program with another name, and one that is half written.
#[test]
fn an_install_goes_on_after_one_that_was_cut() {
    let own = Own::new();
    own.install("1.0.0").unwrap();
    let app = &own.places.app;
    let old = app.join("dolfterm.exe.111.old");
    fs::rename(own.places.program(), &old).unwrap();
    fs::write(app.join("dolfterm.exe.tmp-111-0"), b"1.").unwrap();
    // It fails again: the only program that there is stays.
    let held = held(&own.places.uninstaller());
    let failed = own.install("1.1.0");
    assert!(
        matches!(failed, Err(SetupError::Write { .. })),
        "{failed:?}"
    );
    assert_eq!(fs::read(&old).unwrap(), b"1.0.0");
    drop(held);
    own.install("1.1.0").unwrap();
    assert_eq!(fs::read(own.places.program()).unwrap(), b"1.1.0");
    let names = fs::read_dir(app).unwrap().map(|e| e.unwrap().file_name());
    let names: Vec<_> = names.collect();
    assert_eq!(names.len(), 3, "{names:?}");
}

#[test]
fn two_installers_do_not_work_at_once() {
    let own = Own::new();
    own.install("1.0.0").unwrap();
    let working = begin(&own.places).unwrap();
    let second = own.install("1.1.0");
    assert!(matches!(second, Err(SetupError::Busy)), "{second:?}");
    let removal = uninstall(&own.places, &own.setup());
    assert!(matches!(removal, Err(SetupError::Busy)), "{removal:?}");
    assert_eq!(fs::read(own.places.program()).unwrap(), b"1.0.0");
    drop(working);
    own.install("1.1.0").unwrap();
}

#[test]
fn the_version_installed_is_known() {
    let own = Own::new();
    assert_eq!(installed(&own.places), None);
    own.install("1.0.0").unwrap();
    assert_eq!(installed(&own.places).as_deref(), Some("1.0.0"));
    // Its entry alone is not an install.
    fs::remove_file(own.places.program()).unwrap();
    assert_eq!(installed(&own.places), None);
}

#[test]
fn an_installer_without_a_program_writes_nothing() {
    let own = Own::new();
    let nothing = own.install("");
    assert!(matches!(nothing, Err(SetupError::Empty)), "{nothing:?}");
    assert!(!own.places.app.exists());
    assert!(own.key().is_err());
}
