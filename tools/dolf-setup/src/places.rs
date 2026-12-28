//! Where things go. Everything belongs to the user: nothing needs an administrator.

use std::path::{Path, PathBuf};

use dolf_platform::paths;

/// Where Windows lists the programs of the user, under `HKEY_CURRENT_USER`.
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\DolfTerm";

/// The files in the folder of the program.
pub(crate) const PROGRAM: &str = "dolfterm.exe";
pub(crate) const UNINSTALLER: &str = "uninstall.exe";
pub(crate) const NOTICES: &str = "THIRD-PARTY.txt";

/// The places an install touches, and nothing else.
#[derive(Debug, Clone)]
pub(crate) struct Places {
    /// The folder of the program.
    pub(crate) app: PathBuf,
    /// The shortcut of the Start menu.
    pub(crate) shortcut: PathBuf,
    /// The key of Settings > Apps, under `HKEY_CURRENT_USER`.
    pub(crate) key: String,
    /// Where temporary files go.
    pub(crate) temp: PathBuf,
}

impl Places {
    /// Those of this user; `None` if Windows does not say where they are.
    pub(crate) fn of_user() -> Option<Places> {
        Some(Places {
            app: paths::user_programs_dir()?.join("DolfTerm"),
            shortcut: paths::start_menu_dir()?.join("DolfTerm.lnk"),
            key: UNINSTALL_KEY.to_owned(),
            temp: std::env::temp_dir(),
        })
    }

    /// Those of a test, in the folder `dir` and with a key named after it: never the user's.
    pub(crate) fn under(dir: &Path) -> Places {
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        Places {
            app: dir.join("programs").join("DolfTerm"),
            shortcut: dir.join("DolfTerm.lnk"),
            key: format!(r"Software\DolfTerm-test-{name}"),
            temp: dir.to_path_buf(),
        }
    }

    pub(crate) fn program(&self) -> PathBuf {
        self.app.join(PROGRAM)
    }

    pub(crate) fn uninstaller(&self) -> PathBuf {
        self.app.join(UNINSTALLER)
    }

    /// The folder where the programs of the user go.
    pub(crate) fn programs(&self) -> Option<&Path> {
        self.app.parent()
    }

    /// The file that one installer has while it works.
    pub(crate) fn lock(&self) -> PathBuf {
        self.app.with_extension("lock")
    }

    /// Where the uninstaller can go while it still runs. The second one is on the disk of the
    /// program: a file that runs cannot be moved to another.
    pub(crate) fn away(&self) -> Vec<&Path> {
        let temp = Some(self.temp.as_path());
        [temp, self.programs()].into_iter().flatten().collect()
    }
}
