//! Launching the real `dolfterm.exe` for integration tests.
//!
//! Every launch gets its own temporary directory with a `config.toml` passed through `--config`
//! (the user's configuration is never read) that selects the Command Prompt, and the directory is
//! also the working directory of the app and its shell. Logs go to its `logs` subdirectory
//! (`--log-dir`), never to the user's log directory, and `state.toml` to its `state`
//! subdirectory (`--test-state-dir`, a debug-only flag: the suite runs on debug builds) or the
//! test host's, never to the user's. Input reaches the app only through `ui_probe`, which posts
//! to the app's own window after checking that it owns it. Every wait is bounded, and a launched
//! app that is still running when the test ends is killed.
// Every test binary uses its own part of this module.
#![allow(dead_code, unused_imports, clippy::unwrap_used, clippy::expect_used)]

pub(crate) mod access;
mod agents;
mod commands;
pub(crate) mod fields;
mod pointer;

use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use dolf_render::RectF;
use tempfile::TempDir;

use dolf_uiprobe as ui_probe;

pub(crate) use commands::{
    CLOSE_TAB, FOCUS_DOWN, FOCUS_LEFT, FOCUS_RIGHT, FOCUS_UP, MAXIMIZE, NEW_TAB, NEXT_TAB,
    PREV_TAB, SPLIT_DOWN, SPLIT_RIGHT, VK_ESCAPE, VK_F5, VK_RETURN,
};
pub(crate) use pointer::{MK_LBUTTON, content, header, px, scale};

// How long the app or a shell may take, on a computer that is also compiling. A longer limit only
// makes a failure slower.
pub(crate) const WINDOW_TIMEOUT: Duration = Duration::from_secs(10);
/// A shell starts and answers.
pub(crate) const SHELL_START: Duration = Duration::from_secs(20);
/// The app writes what a test command asks for.
pub(crate) const ANSWER: Duration = Duration::from_secs(10);
/// The app ends once it is asked to.
const EXIT: Duration = Duration::from_secs(30);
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

/// The folder of the launch directory given with `--test-state-dir` (debug builds only): a
/// launch without the test host keeps `state.toml` there, never in the user's
/// `%LOCALAPPDATA%\DolfTerm` (with the test host it lives in the host's folder).
const STATE_DIR: &str = "state";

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
        // Sizes, captures and mappings in the window's physical pixels.
        ui_probe::init_dpi_awareness();
        let config_text = format!("default_shell = \"Command Prompt\"\n{config}");
        let config = dir.path().join("config.toml");
        std::fs::write(&config, config_text).unwrap();
        let logs = dir.path().join("logs");
        std::fs::create_dir(&logs).unwrap();
        let state = dir.path().join(STATE_DIR);
        std::fs::create_dir(&state).unwrap();
        let child = Command::new(exe())
            .arg("--config")
            .arg(&config)
            .arg("--log-dir")
            .arg(&logs)
            .arg("--test-state-dir")
            .arg(&state)
            .args(extra)
            .env("PATH", agents::path_var(dir.path()))
            // What must not be in the log is looked for in all of it.
            .env("DOLFTERM_LOG", "debug")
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

    /// Everything the app logged so far.
    pub(crate) fn log_text(&self) -> String {
        std::fs::read_dir(self.log_dir())
            .unwrap()
            .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
            .collect()
    }

    /// How many projects were read so far, for the headers of the panes. The log says it, so that
    /// nobody has to ask the app: a message wakes it, and would hide that it does not wake by
    /// itself.
    pub(crate) fn project_readings(&self) -> usize {
        self.log_text().matches("project read").count()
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

    /// The exit status, if the app ends within [`EXIT`].
    pub(crate) fn wait_exit(&mut self) -> Option<ExitStatus> {
        let deadline = Instant::now() + EXIT;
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

    /// The number of child processes named `exe` (the shells of the tabs).
    pub(crate) fn count_children(&self, exe: &str) -> usize {
        ui_probe::child_processes(self.pid)
            .unwrap()
            .iter()
            .filter(|c| c.exe.eq_ignore_ascii_case(exe))
            .count()
    }

    /// Waits up to `timeout` for exactly `n` child processes named `exe`; returns the last count.
    pub(crate) fn wait_children(
        &self,
        exe: &str,
        n: usize,
        timeout: Duration,
    ) -> Result<(), usize> {
        let deadline = Instant::now() + timeout;
        loop {
            let count = self.count_children(exe);
            if count == n {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(count);
            }
            thread::sleep(POLL);
        }
    }

    /// Waits up to `timeout` for the title of the active tab to satisfy `pred`; returns the
    /// last one. The window shows a tab's title as `"{title} — DolfTerm"` (and `"DolfTerm"`
    /// when it has none); `pred` gets the tab's part, without the suffix.
    pub(crate) fn wait_title(
        hwnd: isize,
        timeout: Duration,
        pred: impl Fn(&str) -> bool,
    ) -> Result<String, String> {
        let deadline = Instant::now() + timeout;
        loop {
            let text = ui_probe::window_text(hwnd);
            let title = tab_title(&text).to_owned();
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

/// The suffix the window adds to the active tab's title.
pub(crate) const TITLE_SUFFIX: &str = " — DolfTerm";

/// The tab's part of a window title (see [`Dolfterm::wait_title`]).
pub(crate) fn tab_title(window_text: &str) -> &str {
    if window_text == "DolfTerm" {
        return "";
    }
    window_text
        .strip_suffix(TITLE_SUFFIX)
        .unwrap_or(window_text)
}

impl Dolfterm {
    /// Posts a tab command (`NEW_TAB`, ...) to the app's own window. Only a debug build
    /// launched with `--test-host-dir` acts on it.
    pub(crate) fn tab_command(&self, hwnd: isize, cmd: u32) {
        ui_probe::post_test_command(hwnd, self.pid, cmd).unwrap();
    }

    /// The launch directory: the working directory of the app and of its shells.
    pub(crate) fn work_dir(&self) -> PathBuf {
        self.dir.path().to_path_buf()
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

/// Where the New session view's buttons are, in client pixels.
pub(crate) struct NewSessionPoints {
    /// Inside the folder button, at the left of the view's column.
    pub(crate) folder: (i32, i32),
    /// Inside Open terminal, at the right of the column.
    pub(crate) open_terminal: (i32, i32),
    /// The button that starts the agent, inside the prompt.
    pub(crate) send: (i32, i32),
}

impl Dolfterm {
    /// The New session view's buttons with `tabs` tabs and the sidebar open. In the row over the
    /// prompt, 32 DIP high and 12 above it, the folder button starts at the left and Open
    /// terminal ends at the right, whatever the text widths.
    pub(crate) fn new_session_points(&self, hwnd: isize, tabs: usize) -> NewSessionPoints {
        let prompt = dolf_ui::NewSessionLayout::prompt_in(self.chrome(hwnd, tabs, true).pane);
        let (left, col_w) = (prompt.x, prompt.w);
        let top = prompt.y - 12.0 - 32.0;
        let at = |x: f32| {
            Self::center_px(
                hwnd,
                RectF {
                    x,
                    y: top,
                    w: 0.0,
                    h: 32.0,
                },
            )
        };
        // In the prompt's bottom right corner: 14 DIP from both sides, 28 wide.
        let (x, y) = (left + col_w - 42.0, prompt.y + prompt.h - 42.0);
        let send = RectF {
            x,
            y,
            w: 28.0,
            h: 28.0,
        };
        NewSessionPoints {
            folder: at(left + 20.0),
            open_terminal: at(left + col_w - 14.0),
            send: Self::center_px(hwnd, send),
        }
    }

    /// Opens a terminal tab the way a user does: `NewTab` opens the New session view, and Enter
    /// (after the `WM_SETFOCUS` a real activation delivers: view actions need the focus, S20)
    /// opens a terminal in its folder. Returns once the view showed; the shell starts later.
    pub(crate) fn open_terminal_tab(&self, hwnd: isize) {
        self.tab_command(hwnd, NEW_TAB);
        let title = Self::wait_title(hwnd, Duration::from_secs(5), |t| t == "New session");
        assert!(
            title.is_ok(),
            "the New session view did not open: {title:?}"
        );
        self.press_enter(hwnd);
    }

    /// Enter in a view, which takes it only with the focus (S20).
    pub(crate) fn press_enter(&self, hwnd: isize) {
        ui_probe::post_focus(hwnd, self.pid).unwrap();
        ui_probe::post_key(hwnd, self.pid, VK_RETURN).unwrap();
    }

    /// Writes the folder the test host's picker answers with (`pick-folder.txt`).
    pub(crate) fn set_picked_folder(&self, folder: &std::path::Path) {
        std::fs::write(
            self.host_dir().join("pick-folder.txt"),
            folder.to_str().unwrap(),
        )
        .unwrap();
    }
}
