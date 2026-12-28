//! The state of the text fields and the tooltip of a launched app, and the shell and capture
//! helpers of their tests.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use dolf_render::RectF;
use dolf_uiprobe as ui_probe;

use super::{Dolfterm, VK_RETURN};

/// Test commands: open the search bar, write the state of the fields, and rest the pointer on
/// the `+` button.
pub(crate) const FIND: u32 = 12;
const DUMP_FIELDS: u32 = 13;
pub(crate) const REST_ON_PLUS: u32 = 14;

pub(crate) const VK_F3: u16 = 0x72;

/// How long a shell may take to start and answer.
pub(crate) const SHELL_START: Duration = Duration::from_secs(10);
/// How long the window may take to do what a key or a click asks.
const UI_TIMEOUT: Duration = Duration::from_secs(5);

/// One `fields.txt`: which field has the focus, and lengths and counts.
#[derive(Debug, Default)]
pub(crate) struct FieldsNow(HashMap<String, String>);

impl FieldsNow {
    pub(crate) fn focus(&self) -> &str {
        self.0.get("focus").map_or("?", String::as_str)
    }

    /// The number `name`; -1 if the app did not write it.
    pub(crate) fn num(&self, name: &str) -> i64 {
        self.0.get(name).and_then(|v| v.parse().ok()).unwrap_or(-1)
    }
}

impl Dolfterm {
    /// The state of the fields now; empty if the app does not answer.
    pub(crate) fn fields(&self, hwnd: isize) -> FieldsNow {
        let path = self.host_dir().join("fields.txt");
        let _ = std::fs::remove_file(&path);
        self.tab_command(hwnd, DUMP_FIELDS);
        let deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < deadline {
            if let Ok(text) = std::fs::read_to_string(&path) {
                let pairs = text.split_whitespace().filter_map(|p| p.split_once('='));
                return FieldsNow(
                    pairs
                        .map(|(name, value)| (name.to_owned(), value.to_owned()))
                        .collect(),
                );
            }
            thread::sleep(Duration::from_millis(10));
        }
        FieldsNow::default()
    }

    /// The fields once they satisfy `pred`, or the last ones after `timeout`.
    fn fields_within(
        &self,
        hwnd: isize,
        timeout: Duration,
        pred: impl Fn(&FieldsNow) -> bool,
    ) -> Result<FieldsNow, FieldsNow> {
        let deadline = Instant::now() + timeout;
        loop {
            let now = self.fields(hwnd);
            if pred(&now) {
                return Ok(now);
            }
            if Instant::now() >= deadline {
                return Err(now);
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits until the fields satisfy `pred` and returns them; panics with `what` otherwise.
    #[track_caller]
    pub(crate) fn wait_fields(
        &self,
        hwnd: isize,
        what: &str,
        pred: impl Fn(&FieldsNow) -> bool,
    ) -> FieldsNow {
        match self.fields_within(hwnd, UI_TIMEOUT, pred) {
            Ok(now) => now,
            Err(now) => panic!("{what}: {now:?}"),
        }
    }

    /// Does `act` as the focused window and waits until the fields satisfy `pred`. The app
    /// ignores clicks and Enter without the focus (S20), and the window of another test may take
    /// it right after the posted `WM_SETFOCUS`: an `act` without effect is done again.
    #[track_caller]
    pub(crate) fn act_focused(
        &self,
        hwnd: isize,
        what: &str,
        act: impl Fn(),
        pred: impl Fn(&FieldsNow) -> bool,
    ) {
        let mut last = FieldsNow::default();
        for _ in 0..4 {
            ui_probe::post_focus(hwnd, self.pid).unwrap();
            act();
            match self.fields_within(hwnd, Duration::from_secs(2), &pred) {
                Ok(_) => return,
                Err(now) => last = now,
            }
        }
        panic!("{what}: {last:?}");
    }

    /// Clicks the centre of `rect` (DIPs) until the fields satisfy `pred`.
    #[track_caller]
    pub(crate) fn click_focused(
        &self,
        hwnd: isize,
        what: &str,
        rect: RectF,
        pred: impl Fn(&FieldsNow) -> bool,
    ) {
        let at = Self::center_px(hwnd, rect);
        self.act_focused(hwnd, what, || self.left_click(hwnd, at), pred);
    }

    /// Enter in the New session view on the screen: its terminal takes the place of the view.
    #[track_caller]
    pub(crate) fn enter_new_session(&self, hwnd: isize) {
        let enter = || ui_probe::post_key(hwnd, self.pid, VK_RETURN).unwrap();
        self.act_focused(hwnd, "Enter opened no terminal", enter, |f| {
            f.focus() == "none"
        });
    }

    /// Runs `title {title}` in the active shell and waits for it: the shell got exactly that
    /// line, whatever was typed elsewhere before.
    #[track_caller]
    pub(crate) fn run_title(&self, hwnd: isize, title: &str) {
        self.type_text(hwnd, &format!("title {title}\r"));
        let seen = Self::wait_title(hwnd, SHELL_START, |t| t == title);
        assert!(seen.is_ok(), "the shell did not answer {title}: {seen:?}");
    }

    /// The window of the app, once its shell answers.
    pub(crate) fn ready_window(&self) -> isize {
        let hwnd = self.window();
        assert!(self.wait_child("cmd.exe", SHELL_START).is_some());
        self.run_title(hwnd, "READY");
        hwnd
    }

    /// Closes the window and waits for the app to end.
    pub(crate) fn close(mut self, hwnd: isize) {
        ui_probe::post_close(hwnd, self.pid).unwrap();
        assert!(self.wait_exit(Duration::from_secs(8)).is_some());
    }

    /// Saves the client area as `name` (a BMP) when `DOLF_E2E_CAPTURE_DIR` is set, for a report.
    pub(crate) fn keep_capture(&self, hwnd: isize, name: &str) {
        if let Some(dir) = std::env::var_os("DOLF_E2E_CAPTURE_DIR") {
            let shot = self
                .wait_stable_capture(hwnd, Duration::from_millis(300), UI_TIMEOUT)
                .expect("the window did not settle");
            write_bmp(&PathBuf::from(dir).join(name), &shot);
        }
    }
}

/// Writes `shot` as a 32-bit top-down BMP.
fn write_bmp(path: &Path, shot: &ui_probe::Capture) {
    const HEADERS: u32 = 54;
    let size = u32::try_from(shot.bgra.len()).unwrap();
    let mut out = Vec::with_capacity(shot.bgra.len() + 54);
    out.extend_from_slice(b"BM");
    for v in [HEADERS + size, 0, HEADERS, 40] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&i32::try_from(shot.width).unwrap().to_le_bytes());
    // A negative height: rows top to bottom, as captured.
    out.extend_from_slice(&(-i32::try_from(shot.height).unwrap()).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    for v in [0, size, 2835, 2835, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&shot.bgra);
    std::fs::write(path, out).unwrap();
}
