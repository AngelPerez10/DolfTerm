//! Where things go. Everything belongs to the user: nothing needs an administrator.

use std::path::{Path, PathBuf};

use dolf_platform::paths;

/// Where Windows lists the programs of the user, under `HKEY_CURRENT_USER`.
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\DolfTerm";

/// The places an install touches, and nothing else.
#[derive(Debug, Clone)]
pub(crate) struct Places {
    /// The folder of the program.
    pub(crate) app: PathBuf,
    /// The shortcut of the Start menu.
    pub(crate) shortcut: PathBuf,
    /// The key of Settings > Apps, under `HKEY_CURRENT_USER`.
    pub(crate) key: String,
}

impl Places {
    /// Those of this user; `None` if Windows does not say where they are.
    pub(crate) fn of_user() -> Option<Places> {
        Some(Places {
            app: paths::user_programs_dir()?.join("DolfTerm"),
            shortcut: paths::start_menu_dir()?.join("DolfTerm.lnk"),
            key: UNINSTALL_KEY.to_owned(),
        })
    }

    /// Those of a test, in the folder `dir` and with a key named after it: never the user's.
    pub(crate) fn under(dir: &Path) -> Places {
        let name = dir.file_name().unwrap_or_default().to_string_lossy();
        Places {
            app: dir.join("programs").join("DolfTerm"),
            shortcut: dir.join("DolfTerm.lnk"),
            key: format!(r"Software\DolfTerm-test-{name}"),
        }
    }

    pub(crate) fn program(&self) -> PathBuf {
        self.app.join("dolfterm.exe")
    }

    pub(crate) fn uninstaller(&self) -> PathBuf {
        self.app.join("uninstall.exe")
    }

    pub(crate) fn notices(&self) -> PathBuf {
        self.app.join("THIRD-PARTY.txt")
    }
}
