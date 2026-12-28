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
        assert_eq!(fs::read(places.notices()).unwrap(), b"licences");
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

#[test]
fn the_uninstaller_removes_the_folder_it_runs_from() {
    let own = Own::new();
    own.install("1.0.0").unwrap();
    let mut running = run_copy(&own.places.uninstaller());
    // Written in another way.
    let itself = own.places.app.join(r"..\DOLFTERM\Uninstall.exe");
    let removed = uninstall(&own.places, &itself);
    running.kill().unwrap();
    running.wait().unwrap();
    let left = format!("dolfterm-uninstall-{}.exe", std::process::id());
    fs::remove_file(std::env::temp_dir().join(left)).unwrap();
    removed.unwrap();
    assert!(!own.places.app.exists());
}

#[test]
fn an_installer_without_a_program_writes_nothing() {
    let own = Own::new();
    let nothing = own.install("");
    assert!(matches!(nothing, Err(SetupError::Empty)), "{nothing:?}");
    assert!(!own.places.app.exists());
    assert!(own.key().is_err());
}
