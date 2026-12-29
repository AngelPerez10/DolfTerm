//! The test host: its folder, the tab and pane commands and the keys a view takes.

use std::path::PathBuf;

use tempfile::TempDir;

use super::{Dolfterm, toml_literal};

/// The tab commands of `"DolfTerm.TestCommand"` (wParam).
pub(crate) const NEW_TAB: u32 = 1;
pub(crate) const CLOSE_TAB: u32 = 2;
pub(crate) const NEXT_TAB: u32 = 3;
pub(crate) const PREV_TAB: u32 = 4;

/// The pane commands of `"DolfTerm.TestCommand"` (wParam): split the focused pane, the new one
/// to the right or below, and move the focus to a neighbouring pane.
pub(crate) const SPLIT_RIGHT: u32 = 6;
pub(crate) const SPLIT_DOWN: u32 = 7;
pub(crate) const FOCUS_LEFT: u32 = 8;
pub(crate) const FOCUS_RIGHT: u32 = 9;
pub(crate) const FOCUS_UP: u32 = 10;
pub(crate) const FOCUS_DOWN: u32 = 11;
/// Maximize the focused pane, or restore it.
pub(crate) const MAXIMIZE: u32 = 19;

/// The test host's directory inside the launch directory (`--test-host-dir`).
const HOST_DIR: &str = "host";

/// `VK_RETURN`, `VK_ESCAPE` and `VK_F5`.
pub(crate) const VK_RETURN: u16 = 0x0D;
pub(crate) const VK_ESCAPE: u16 = 0x1B;

#[cfg(debug_assertions)]
pub(crate) const VK_F5: u16 = 0x74;

impl Dolfterm {
    /// Launches the app with `--test-host-dir` (debug builds only): the clipboard and the dialogs
    /// are files in [`Dolfterm::host_dir`], so the user's clipboard is never touched and no
    /// dialog is ever shown. `clipboard`, if given, is written to `clipboard.txt` first.
    pub(crate) fn launch_with_test_host(clipboard: Option<&str>) -> Dolfterm {
        Self::launch_with_test_host_and(clipboard, &[])
    }

    /// [`Dolfterm::launch_with_test_host`] plus `extra` arguments (debug-only flags such as
    /// `--dev-usage-fixture`).
    pub(crate) fn launch_with_test_host_and(clipboard: Option<&str>, extra: &[&str]) -> Dolfterm {
        let dir = tempfile::tempdir().unwrap();
        Self::launch_with_test_host_in(dir, clipboard, extra)
    }

    /// [`Dolfterm::launch_with_test_host_and`] in `dir`, which may have files already.
    pub(super) fn launch_with_test_host_in(
        dir: TempDir,
        clipboard: Option<&str>,
        extra: &[&str],
    ) -> Dolfterm {
        let host = dir.path().join(HOST_DIR);
        std::fs::create_dir(&host).unwrap();
        if let Some(text) = clipboard {
            std::fs::write(host.join("clipboard.txt"), text).unwrap();
        }
        let start = toml_literal(dir.path());
        let host = host.to_str().unwrap().to_owned();
        let mut args = vec!["--test-host-dir", host.as_str()];
        args.extend_from_slice(extra);
        Self::launch_in(dir, &format!("starting_directory = {start}\n"), &args)
    }

    /// The directory given to the app with `--test-host-dir`.
    pub(crate) fn host_dir(&self) -> PathBuf {
        self.dir.path().join(HOST_DIR)
    }
}
