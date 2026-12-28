//! Waiting for what the app shows, and driving its views.

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use dolf_render::RectF;
use dolf_uiprobe as ui_probe;

use super::chrome::write_bmp;
use super::common;
use super::common::Dolfterm;

pub(super) const SHELL_START: Duration = Duration::from_secs(10);

/// Reads `file` once it holds a complete line (the shell writes it asynchronously).
pub(super) fn wait_line(file: &std::path::Path, timeout: Duration) -> Option<String> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Ok(text) = std::fs::read_to_string(file)
            && text.ends_with('\n')
        {
            return Some(text.trim_end().to_owned());
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Waits up to `timeout` for `path` to exist.
pub(super) fn wait_file(path: &std::path::Path, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while !path.exists() {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
    true
}

// Selection, clipboard, paste and scrolling. These run with `--test-host-dir` (debug builds
// only): the clipboard and the dialogs are files in the host directory, so the user's clipboard
// is never read or written and no dialog is shown. Input is posted to the app's own window
// (never `SendInput`), and nothing takes the focus.

/// Waits until the shell runs a typed command. The shell process exists a little before the app
/// has taken over its session, and a paste before that is ignored (typed keys are kept).
#[cfg(debug_assertions)]
pub(super) fn wait_shell_ready(app: &Dolfterm, hwnd: isize) {
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, "title DOLFREADY\r");
    let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "DOLFREADY");
    assert!(title.is_ok(), "the shell did not answer: {title:?}");
}

/// The text of `name` in the test host directory, waiting up to `timeout` for `pred` to hold.
#[cfg(debug_assertions)]
pub(super) fn wait_host_file(
    app: &Dolfterm,
    name: &str,
    timeout: Duration,
    pred: impl Fn(Option<&str>) -> bool,
) -> Result<Option<String>, Option<String>> {
    let path = app.host_dir().join(name);
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let text = std::fs::read_to_string(&path).ok();
        if pred(text.as_deref()) {
            return Ok(text);
        }
        if std::time::Instant::now() >= deadline {
            return Err(text);
        }
        thread::sleep(Duration::from_millis(50));
    }
}

/// Posts each character of `text` as a key press and release of its own virtual key (letters,
/// digits and space; `'\r'` is Enter), the way a keyboard would send it.
pub(super) fn type_keys(app: &Dolfterm, hwnd: isize, text: &str) {
    for ch in text.chars() {
        let vk = match ch {
            '\r' => 0x0D,
            ' ' => 0x20,
            c if c.is_ascii_digit() || c.is_ascii_lowercase() => {
                u16::from(c.to_ascii_uppercase() as u8)
            }
            c => panic!("no key for {c:?}"),
        };
        ui_probe::post_key(hwnd, app.pid, vk).unwrap();
    }
}

// Tabs. The tab shortcuts cannot be posted (the modifiers are read with `GetKeyState`, which a
// post does not change), so these use the debug-only `"DolfTerm.TestCommand"` hook, which the app
// honours only with `--test-host-dir`.

/// Waits until the shell of the active tab runs a typed command: its title becomes `title`.
#[cfg(debug_assertions)]
pub(super) fn wait_tab_ready(app: &Dolfterm, hwnd: isize, title: &str) {
    app.type_text(hwnd, &format!("title {title}\r"));
    let got = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == title);
    assert!(got.is_ok(), "the shell of the tab did not answer: {got:?}");
}

// The window chrome: title bar, tabs and sidebar drawn around the terminal, and the mouse routed
// between them. Clicks are posted to the app's own window; nothing takes the focus.

/// The colour (`0xRRGGBB`) of the client pixel `p` in `shot`.
pub(super) fn pixel(shot: &ui_probe::Capture, p: (i32, i32)) -> u32 {
    let column = usize::try_from(p.0).unwrap();
    let row = usize::try_from(p.1).unwrap();
    let at = (row * shot.width as usize + column) * 4;
    let bgra = &shot.bgra[at..at + 4];
    (u32::from(bgra[2]) << 16) | (u32::from(bgra[1]) << 8) | u32::from(bgra[0])
}

/// Whether the colours `a` and `b` (`0xRRGGBB`) differ by at most 2 on every channel.
pub(super) fn near_color(a: u32, b: u32) -> bool {
    (0..3).all(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF) <= 2)
}

/// Whether any pixel inside the client rectangle `r` (DIPs) differs between `a` and `b`.
pub(super) fn changed_inside(
    hwnd: isize,
    a: &ui_probe::Capture,
    b: &ui_probe::Capture,
    r: RectF,
) -> bool {
    let s = common::scale(hwnd);
    let (x0, y0) = (common::px(r.x * s), common::px(r.y * s));
    let x1 = common::px((r.x + r.w) * s).min(i32::try_from(a.width).unwrap());
    let y1 = common::px((r.y + r.h) * s).min(i32::try_from(a.height).unwrap());
    (y0..y1).any(|y| (x0..x1).any(|x| pixel(a, (x, y)) != pixel(b, (x, y))))
}

/// Opens a second tab with `+` and Open terminal; the first is titled `uno` and the second
/// `dos`. Needs the test host (Open terminal saves state.toml).
#[cfg(debug_assertions)]
pub(super) fn two_titled_tabs(app: &Dolfterm, hwnd: isize) {
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, "title uno\r");
    let got = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "uno");
    assert!(got.is_ok(), "{got:?}");
    let l = app.chrome(hwnd, 1, true);
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, l.new_tab));
    let got = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "New session");
    assert!(got.is_ok(), "{got:?}");
    app.chrome_click(hwnd, app.new_session_points(hwnd, 2).open_terminal);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    app.type_text(hwnd, "title dos\r");
    let got = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "dos");
    assert!(got.is_ok(), "{got:?}");
}

// The New session view (3.4): `+` opens it, Open terminal replaces it with a terminal tab in the
// chosen folder. The folder picker of the test host answers from `pick-folder.txt`, and
// state.toml lives in the test host's directory, never in the user's.

/// Opens the New session view with a click on `+` (one tab open) and waits for it.
#[cfg(debug_assertions)]
pub(super) fn open_new_session_view(app: &Dolfterm, hwnd: isize) {
    let l = app.chrome(hwnd, 1, true);
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, l.new_tab));
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "New session");
    assert!(
        title.is_ok(),
        "the New session view did not open: {title:?}"
    );
}

/// Clicks the view's folder button, whose picker answers `folder`, and waits until the view
/// shows the new folder (the capture changes).
#[cfg(debug_assertions)]
pub(super) fn pick_folder_in_view(app: &Dolfterm, hwnd: isize, folder: &std::path::Path) {
    app.set_picked_folder(folder);
    let before = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(5))
        .expect("the window did not settle");
    app.chrome_click(hwnd, app.new_session_points(hwnd, 2).folder);
    assert!(
        app.wait_capture_change(hwnd, &before, Duration::from_secs(5)),
        "the view did not show the picked folder"
    );
}

// Agent status in the sidebar. A fake agent (the `fake_agent` example, built by `cargo test`)
// is copied into the launch directory as `claude.exe` and started from the shell with typed
// text posted to the app's own window: the real Claude Code or Codex never runs. The rows are
// read back with the debug-only test command 5, which writes them to `rows.txt` in the test
// host's folder.

/// `"DolfTerm.TestCommand"` 5: write the sidebar rows to `<host>/rows.txt`.
#[cfg(debug_assertions)]
const DUMP_ROWS: u32 = 5;

/// The sidebar rows now, one `tab=<i> logo=<idx|terminal> status=<idle|working|done>
/// pane=<id> focused=<0|1> cols=<n> rows=<n> rect=<x>,<y>,<w>,<h>` each.
#[cfg(debug_assertions)]
pub(super) fn rows(app: &Dolfterm, hwnd: isize) -> Option<Vec<String>> {
    let path = app.host_dir().join("rows.txt");
    let _ = std::fs::remove_file(&path);
    app.tab_command(hwnd, DUMP_ROWS);
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    loop {
        if let Ok(text) = std::fs::read_to_string(&path) {
            return Some(text.lines().map(str::to_owned).collect());
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Waits up to `timeout` for the rows to satisfy `pred`; returns the last ones.
#[cfg(debug_assertions)]
pub(super) fn wait_rows(
    app: &Dolfterm,
    hwnd: isize,
    timeout: Duration,
    pred: impl Fn(&[String]) -> bool,
) -> Result<Vec<String>, Vec<String>> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let now = rows(app, hwnd).unwrap_or_default();
        if pred(&now) {
            return Ok(now);
        }
        if std::time::Instant::now() >= deadline {
            return Err(now);
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Whether `rows` has a row of tab `tab` with exactly `logo` and `status` (the pane fields
/// that follow do not matter here).
#[cfg(debug_assertions)]
pub(super) fn has_row(rows: &[String], tab: usize, logo: &str, status: &str) -> bool {
    let want = format!("tab={tab} logo={logo} status={status} ");
    rows.iter().any(|r| r.starts_with(&want))
}

/// Saves the client area as a BMP when `DOLF_E2E_CAPTURE_DIR` is set (for a report).
#[cfg(debug_assertions)]
pub(super) fn keep_capture(app: &Dolfterm, hwnd: isize, name: &str) {
    if let Some(dir) = std::env::var_os("DOLF_E2E_CAPTURE_DIR") {
        let shot = ui_probe::capture_client(hwnd, app.pid).unwrap();
        write_bmp(&PathBuf::from(dir).join(name), &shot);
    }
}
