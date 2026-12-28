//! The agents the app finds: only stand-ins. A test that presses Enter in New session must never
//! start a real one, so the app does not get the user's `PATH`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::{Dolfterm, exe};

/// The only folder of the `PATH` with agents, in the test's own.
const AGENTS_DIR: &str = "agents";

/// The `PATH` of the app in the test's folder `dir`: the stand-ins and Windows.
pub(super) fn path_var(dir: &Path) -> OsString {
    let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    let system = windows.join("System32");
    let powershell = system.join(r"WindowsPowerShell\v1.0");
    std::env::join_paths([dir.join(AGENTS_DIR), system, windows, powershell]).unwrap()
}

impl Dolfterm {
    /// Launches the app with the example `fake_cli` as each of the agents `names`, and the test
    /// host.
    #[cfg(debug_assertions)]
    pub(crate) fn launch_with_agents(names: &[&str]) -> Dolfterm {
        let dir = tempfile::tempdir().unwrap();
        let agents = dir.path().join(AGENTS_DIR);
        std::fs::create_dir(&agents).unwrap();
        let fake = exe().parent().unwrap().join(r"examples\fake_cli.exe");
        assert!(
            fake.is_file(),
            "{} is missing: `cargo test -p dolf-app` builds the examples",
            fake.display()
        );
        for name in names {
            std::fs::copy(&fake, agents.join(name).with_extension("exe")).unwrap();
        }
        Self::launch_with_test_host_in(dir, None, &[])
    }

    /// The stand-in of the agent `name`.
    #[cfg(debug_assertions)]
    pub(crate) fn agent(&self, name: &str) -> PathBuf {
        let agents = self.work_dir().join(AGENTS_DIR);
        agents.join(name).with_extension("exe")
    }

    /// Where the stand-in ran and its arguments, once it wrote them.
    #[cfg(debug_assertions)]
    pub(crate) fn wait_asked(&self, timeout: Duration) -> Option<Vec<String>> {
        let file = self.work_dir().join(AGENTS_DIR).join("asked.txt");
        let end = Instant::now() + timeout;
        loop {
            if let Ok(text) = std::fs::read_to_string(&file) {
                return Some(text.lines().map(str::to_owned).collect());
            }
            if Instant::now() >= end {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
