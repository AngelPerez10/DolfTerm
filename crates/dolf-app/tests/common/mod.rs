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
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use dolf_render::RectF;
use dolf_ui::ChromeLayout;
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

pub(crate) const WM_LBUTTONDOWN: u32 = 0x0201;
pub(crate) const WM_LBUTTONUP: u32 = 0x0202;
pub(crate) const WM_RBUTTONDOWN: u32 = 0x0204;
pub(crate) const WM_RBUTTONUP: u32 = 0x0205;
pub(crate) const WM_MOUSEWHEEL: u32 = 0x020A;
pub(crate) const WM_MOUSEMOVE: u32 = 0x0200;
pub(crate) const MK_LBUTTON: usize = 0x0001;
const MK_RBUTTON: usize = 0x0002;

/// The test host's directory inside the launch directory (`--test-host-dir`).
const HOST_DIR: &str = "host";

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

    /// A point (physical client pixels) a few pixels inside the first cell of the first row,
    /// with the sidebar open (as the app starts): the pane origin of the chrome layout plus the
    /// padding of 10 DIP, at the window's DPI.
    pub(crate) fn first_cell(hwnd: isize) -> (i32, i32) {
        Self::first_cell_with(hwnd, true)
    }

    /// [`Dolfterm::first_cell`] with the sidebar open or closed.
    pub(crate) fn first_cell_with(hwnd: isize, sidebar_open: bool) -> (i32, i32) {
        let scale = scale(hwnd);
        // The pane origin does not depend on the client size or the tab count.
        let pane = ChromeLayout::compute((1280.0, 800.0), 1, sidebar_open).pane;
        let pad = 10.0 * scale;
        let x = (pane.x * scale).round() + pad;
        let y = (pane.y * scale).round() + pad;
        (px(x) + 3, px(y) + 3)
    }

    /// The chrome layout of the window now, for `tabs` tabs, and its scale (pixels per DIP).
    pub(crate) fn chrome(&self, hwnd: isize, tabs: usize, sidebar_open: bool) -> ChromeLayout {
        let scale = scale(hwnd);
        let capture = ui_probe::capture_client(hwnd, self.pid).unwrap();
        #[allow(clippy::cast_precision_loss)]
        let client = (capture.width as f32 / scale, capture.height as f32 / scale);
        ChromeLayout::compute(client, tabs, sidebar_open)
    }

    /// The client pixel at the centre of the DIP rectangle `r`.
    pub(crate) fn center_px(hwnd: isize, r: RectF) -> (i32, i32) {
        let scale = scale(hwnd);
        (px((r.x + r.w / 2.0) * scale), px((r.y + r.h / 2.0) * scale))
    }

    /// Posts a left click (press and release) at `at`.
    pub(crate) fn left_click(&self, hwnd: isize, at: (i32, i32)) {
        ui_probe::post_mouse(hwnd, self.pid, WM_LBUTTONDOWN, MK_LBUTTON, at.0, at.1).unwrap();
        ui_probe::post_mouse(hwnd, self.pid, WM_LBUTTONUP, 0, at.0, at.1).unwrap();
    }

    /// Posts a left click on the chrome at `at`. The app acts on chrome clicks only while it
    /// believes it has the focus (security rule S20), so the click is preceded by the
    /// `WM_SETFOCUS` a real activation delivers; the post does not take the system focus.
    pub(crate) fn chrome_click(&self, hwnd: isize, at: (i32, i32)) {
        ui_probe::post_focus(hwnd, self.pid).unwrap();
        self.left_click(hwnd, at);
    }

    /// Posts a right click (press and release) at `at`. The app copies or pastes on a right
    /// click only while it believes it has the focus (security rule S11), so the click is
    /// preceded by the `WM_SETFOCUS` a real activation delivers. The post does not take the
    /// system focus from the user's window.
    pub(crate) fn right_click(&self, hwnd: isize, at: (i32, i32)) {
        ui_probe::post_focus(hwnd, self.pid).unwrap();
        ui_probe::post_mouse(hwnd, self.pid, WM_RBUTTONDOWN, MK_RBUTTON, at.0, at.1).unwrap();
        ui_probe::post_mouse(hwnd, self.pid, WM_RBUTTONUP, 0, at.0, at.1).unwrap();
    }

    /// Posts one wheel message of `delta` (120 per notch, positive is up) over the first cell
    /// (the app scrolls only for a wheel over the terminal pane); the message carries the point
    /// in screen coordinates.
    pub(crate) fn wheel(&self, hwnd: isize, delta: i16) {
        let wparam = usize::from(delta.cast_unsigned()) << 16;
        let (x, y) = ui_probe::client_to_screen(hwnd, self.pid, Self::first_cell(hwnd)).unwrap();
        ui_probe::post_mouse(hwnd, self.pid, WM_MOUSEWHEEL, wparam, x, y).unwrap();
    }

    /// Posts one wheel message of `delta` over the client point `at` (the message carries the
    /// point in screen coordinates).
    pub(crate) fn wheel_at(&self, hwnd: isize, at: (i32, i32), delta: i16) {
        let wparam = usize::from(delta.cast_unsigned()) << 16;
        let (x, y) = ui_probe::client_to_screen(hwnd, self.pid, at).unwrap();
        ui_probe::post_mouse(hwnd, self.pid, WM_MOUSEWHEEL, wparam, x, y).unwrap();
    }

    /// Posts a pointer move to the client point `at`, with `buttons` (`MK_*`) held.
    pub(crate) fn mouse_move(&self, hwnd: isize, at: (i32, i32), buttons: usize) {
        ui_probe::post_mouse(hwnd, self.pid, WM_MOUSEMOVE, buttons, at.0, at.1).unwrap();
    }

    /// Posts a left press at `at`.
    pub(crate) fn left_down(&self, hwnd: isize, at: (i32, i32)) {
        ui_probe::post_mouse(hwnd, self.pid, WM_LBUTTONDOWN, MK_LBUTTON, at.0, at.1).unwrap();
    }

    /// Posts a left release at `at`.
    pub(crate) fn left_up(&self, hwnd: isize, at: (i32, i32)) {
        ui_probe::post_mouse(hwnd, self.pid, WM_LBUTTONUP, 0, at.0, at.1).unwrap();
    }

    /// Waits up to `timeout` for a capture that stays identical for `quiet`; returns it.
    pub(crate) fn wait_stable_capture(
        &self,
        hwnd: isize,
        quiet: Duration,
        timeout: Duration,
    ) -> Option<ui_probe::Capture> {
        let deadline = Instant::now() + timeout;
        let mut last = ui_probe::capture_client(hwnd, self.pid).ok()?;
        let mut since = Instant::now();
        loop {
            thread::sleep(Duration::from_millis(50));
            let now = ui_probe::capture_client(hwnd, self.pid).ok()?;
            if now == last {
                if since.elapsed() >= quiet {
                    return Some(now);
                }
            } else {
                last = now;
                since = Instant::now();
            }
            if Instant::now() >= deadline {
                return None;
            }
        }
    }

    /// The capture once it differs from `before`, within `timeout`.
    pub(crate) fn wait_capture_other_than(
        &self,
        hwnd: isize,
        before: &ui_probe::Capture,
        timeout: Duration,
    ) -> Option<ui_probe::Capture> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(now) = ui_probe::capture_client(hwnd, self.pid)
                && now != *before
            {
                return Some(now);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(50));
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

/// Pixels per DIP of `hwnd`.
pub(crate) fn scale(hwnd: isize) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let dpi = ui_probe::window_dpi(hwnd) as f32;
    dpi / 96.0
}

/// `v` rounded to a whole pixel.
pub(crate) fn px(v: f32) -> i32 {
    #[allow(clippy::cast_possible_truncation)]
    let p = v.round() as i32;
    p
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

/// `VK_RETURN`, `VK_ESCAPE` and `VK_F5`.
pub(crate) const VK_RETURN: u16 = 0x0D;
pub(crate) const VK_ESCAPE: u16 = 0x1B;
#[cfg(debug_assertions)]
pub(crate) const VK_F5: u16 = 0x74;

/// Where the New session view's buttons are, in client pixels.
pub(crate) struct NewSessionPoints {
    /// Inside the folder button, at the left of the view's column.
    pub(crate) folder: (i32, i32),
    /// Inside Open terminal, at the right of the column.
    pub(crate) open_terminal: (i32, i32),
}

impl Dolfterm {
    /// The New session view's buttons with `tabs` tabs and the sidebar open. The column is
    /// centred in the pane (720 DIP at most, 32 DIP side margins) and its top row starts at
    /// `max(48, (pane height - 260) / 3)` below the pane's top; the folder button starts at the
    /// column's left and Open terminal ends at its right, whatever the text widths.
    pub(crate) fn new_session_points(&self, hwnd: isize, tabs: usize) -> NewSessionPoints {
        let pane = self.chrome(hwnd, tabs, true).pane;
        let col_w = 720.0_f32.min((pane.w - 64.0).max(0.0));
        let left = pane.x + (pane.w - col_w) / 2.0;
        let top = pane.y + 48.0_f32.max((pane.h - 260.0) / 3.0);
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
        NewSessionPoints {
            folder: at(left + 20.0),
            open_terminal: at(left + col_w - 14.0),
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
