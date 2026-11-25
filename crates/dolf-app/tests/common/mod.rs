//! Launching the real `dolfterm.exe` for integration tests.
//!
//! Every launch gets its own temporary directory with a `config.toml` passed through `--config`
//! (the user's configuration is never read) that selects the Command Prompt, and the directory is
//! also the working directory of the app and its shell. Logs go to its `logs` subdirectory
//! (`--log-dir`), never to the user's log directory. Input reaches the app only through
//! `ui_probe`, which posts to the app's own window after checking that it owns it. Every wait is
//! bounded, and a launched app that is still running when the test ends is killed.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use dolf_uiprobe as ui_probe;
use tempfile::TempDir;

pub(crate) const WINDOW_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const SC_MINIMIZE: usize = 0xF020;
pub(crate) const SC_RESTORE: usize = 0xF120;
const POLL: Duration = Duration::from_millis(20);

pub(crate) fn exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_dolfterm"))
}

/// `path` as a TOML literal string (no escapes; temporary paths contain no `'`).
pub(crate) fn toml_literal(path: &std::path::Path) -> String {
    let text = path.to_str().unwrap();
    assert!(!text.contains('\''), "{text}");
    format!("'{text}'")
}

/// A running `dolfterm.exe`, killed on drop if it has not exited.
pub(crate) struct Dolfterm {
    child: Child,
    pub(crate) pid: u32,
    dir: TempDir,
}

impl Dolfterm {
    /// Launches the app with the test configuration (Command Prompt, starting in the temporary
    /// directory) plus `extra` arguments.
    pub(crate) fn launch(extra: &[&str]) -> Dolfterm {
        let dir = tempfile::tempdir().unwrap();
        let start = toml_literal(dir.path());
        Self::launch_in(dir, &format!("starting_directory = {start}\n"), extra)
    }

    /// Launches the app in `dir` with the Command Prompt plus `config` (more TOML lines).
    pub(crate) fn launch_in(dir: TempDir, config: &str, extra: &[&str]) -> Dolfterm {
        let config_text = format!("default_shell = \"Command Prompt\"\n{config}");
        let config = dir.path().join("config.toml");
        std::fs::write(&config, config_text).unwrap();
        let logs = dir.path().join("logs");
        std::fs::create_dir(&logs).unwrap();
        let child = Command::new(exe())
            .arg("--config")
            .arg(&config)
            .arg("--log-dir")
            .arg(&logs)
            .args(extra)
            .current_dir(dir.path())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        Dolfterm { child, pid, dir }
    }

    /// The directory given to the app with `--log-dir`.
    pub(crate) fn log_dir(&self) -> PathBuf {
        self.dir.path().join("logs")
    }

    /// The app's main window; panics (killing the app) if it does not appear in time.
    pub(crate) fn window(&self) -> isize {
        ui_probe::find_window_of_process(self.pid, WINDOW_TIMEOUT)
            .expect("dolfterm did not show a window in time")
    }

    /// Posts `text` as characters to the app's window.
    pub(crate) fn type_text(&self, hwnd: isize, text: &str) {
        for ch in text.chars() {
            ui_probe::post_char(hwnd, self.pid, ch).unwrap();
        }
    }

    /// The exit status, if the app ends within `timeout`.
    pub(crate) fn wait_exit(&mut self, timeout: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return Some(status);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(POLL);
        }
    }

    pub(crate) fn is_running(&mut self) -> bool {
        self.child.try_wait().unwrap().is_none()
    }

    /// Waits up to `timeout` for a child process named `exe` (the shell) and returns its pid.
    pub(crate) fn wait_child(&self, exe: &str, timeout: Duration) -> Option<u32> {
        let deadline = Instant::now() + timeout;
        loop {
            let children = ui_probe::child_processes(self.pid).unwrap();
            if let Some(c) = children.iter().find(|c| c.exe.eq_ignore_ascii_case(exe)) {
                return Some(c.pid);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(POLL);
        }
    }

    /// Waits up to `timeout` for the window title to satisfy `pred`; returns the last title.
    pub(crate) fn wait_title(
        hwnd: isize,
        timeout: Duration,
        pred: impl Fn(&str) -> bool,
    ) -> Result<String, String> {
        let deadline = Instant::now() + timeout;
        loop {
            let title = ui_probe::window_text(hwnd);
            if pred(&title) {
                return Ok(title);
            }
            if Instant::now() >= deadline {
                return Err(title);
            }
            thread::sleep(POLL);
        }
    }
}

impl Dolfterm {
    /// Whether the client area differs from `before` within `timeout`.
    pub(crate) fn wait_capture_change(
        &self,
        hwnd: isize,
        before: &ui_probe::Capture,
        timeout: Duration,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if ui_probe::capture_client(hwnd, self.pid).is_ok_and(|now| now != *before) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Dolfterm {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        let _ = &self.dir;
    }
}
