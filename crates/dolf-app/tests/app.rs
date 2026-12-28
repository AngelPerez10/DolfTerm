//! End-to-end tests of `dolfterm.exe`: each launches the real binary with a temporary
//! `--config` (Command Prompt) and drives it only through `ui_probe` posts to its own window.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use common::{CLOSE_TAB, Dolfterm, NEW_TAB, NEXT_TAB, PREV_TAB, SC_MINIMIZE, SC_RESTORE};
use dolf_render::RectF;
use dolf_ui::chrome::theme::{OUTPUT_BAR, SIDEBAR_W, SURFACE_2, TAB_ACTIVE};
use dolf_uiprobe::{self as ui_probe, PlatformError};

const SHELL_START: Duration = Duration::from_secs(10);

#[test]
fn manifest_requests_as_invoker() {
    let bytes = std::fs::read(common::exe()).unwrap();
    let has = |needle: &str| bytes.windows(needle.len()).any(|w| w == needle.as_bytes());
    assert!(has(r#"level="asInvoker""#), "no asInvoker manifest");
    assert!(has(r#"uiAccess="false""#), "uiAccess is not false");
    assert!(has("PerMonitorV2"), "no PerMonitorV2 awareness");
    assert!(
        has("{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"),
        "no supportedOS"
    );
    assert!(has("longPathAware"), "no longPathAware setting");
}

#[test]
fn ui_probe_refuses_foreign_window() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    let me = std::process::id();
    // The app's window, named with the wrong owner (this test process): nothing is sent.
    for ch in "exit\r".chars() {
        assert!(matches!(
            ui_probe::post_char(hwnd, me, ch),
            Err(PlatformError::WindowNotOwned { .. })
        ));
    }
    assert!(ui_probe::post_close(hwnd, me).is_err());
    assert!(matches!(
        ui_probe::post_test_command(hwnd, me, CLOSE_TAB),
        Err(PlatformError::WindowNotOwned { .. })
    ));
    assert!(matches!(
        ui_probe::post_focus(hwnd, me),
        Err(PlatformError::WindowNotOwned { .. })
    ));
    assert!(matches!(
        ui_probe::post_focus(ui_probe::desktop_window(), app.pid),
        Err(PlatformError::WindowNotOwned { .. })
    ));
    assert!(matches!(
        ui_probe::post_kill_focus(hwnd, me),
        Err(PlatformError::WindowNotOwned { .. })
    ));
    // A window of another process, named with the app's pid.
    assert!(matches!(
        ui_probe::post_char(ui_probe::desktop_window(), app.pid, 'x'),
        Err(PlatformError::WindowNotOwned { .. })
    ));
    // Had the refused "exit\r" or close been delivered, the app would be gone by now.
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    thread::sleep(Duration::from_millis(1500));
    assert!(app.is_running(), "a refused post reached the app");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
}

#[test]
fn app_opens_a_window_with_a_shell() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert_eq!(ui_probe::window_text(hwnd), "DolfTerm");
    assert!(
        app.wait_child("cmd.exe", SHELL_START).is_some(),
        "the shell was not started"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    let status = app
        .wait_exit(Duration::from_secs(6))
        .expect("dolfterm did not exit after WM_CLOSE");
    assert_eq!(status.code(), Some(0));
}

#[test]
fn app_exits_when_shell_exits() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, "exit\r");
    let status = app
        .wait_exit(Duration::from_secs(5))
        .expect("dolfterm did not exit after the shell exited");
    assert_eq!(status.code(), Some(0));
}

#[test]
fn typed_input_before_the_shell_starts_is_kept() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    // Typed as soon as the window exists, possibly before the session is running.
    app.type_text(hwnd, "exit\r");
    assert!(
        app.wait_exit(Duration::from_secs(SHELL_START.as_secs() + 5))
            .is_some(),
        "early input was lost"
    );
}

#[test]
fn title_follows_the_shell() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, "title dolf-title-probe\r");
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "dolf-title-probe");
    assert!(title.is_ok(), "title stayed {title:?}");
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[test]
fn minimize_and_restore_keeps_session() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    ui_probe::post_syscommand(hwnd, app.pid, SC_MINIMIZE).unwrap();
    // Output while minimised asks for frames that must not be drawn.
    app.type_text(hwnd, "echo while-minimised\r");
    thread::sleep(Duration::from_millis(500));
    ui_probe::post_syscommand(hwnd, app.pid, SC_RESTORE).unwrap();
    thread::sleep(Duration::from_millis(300));
    assert!(app.is_running(), "dolfterm died while minimised");
    // The window still presents new output after the restore.
    let before = ui_probe::capture_client(hwnd, app.pid).unwrap();
    assert!(before.width > 0 && before.height > 0);
    app.type_text(hwnd, "echo dolf-after-restore\r");
    assert!(
        app.wait_capture_change(hwnd, &before, Duration::from_secs(3)),
        "the window was not redrawn after minimise/restore"
    );
    app.type_text(hwnd, "exit\r");
    assert!(
        app.wait_exit(Duration::from_secs(5)).is_some(),
        "the session did not survive minimise/restore"
    );
}

#[test]
fn gui_mitigations_are_active() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    let m = ui_probe::process_mitigations(app.pid).unwrap();
    assert!(m.no_remote_images, "{m:?}");
    assert!(m.no_low_mandatory_label_images, "{m:?}");
    assert!(m.prefer_system32_images, "{m:?}");
    assert!(m.strict_handle_checks, "{m:?}");
    assert!(m.extension_points_disabled, "{m:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
}

/// `--test-panic-after-ms` exists only in debug builds.
#[cfg(debug_assertions)]
#[test]
fn panic_in_ui_closes_sessions() {
    let mut app = Dolfterm::launch(&["--test-panic-after-ms", "3000"]);
    app.window();
    let shell = app
        .wait_child("cmd.exe", SHELL_START)
        .expect("the shell was not started");
    let watched: Vec<_> = ui_probe::child_processes(app.pid)
        .unwrap()
        .into_iter()
        .filter_map(|c| ui_probe::WatchedProcess::open(c.pid).ok().map(|w| (c, w)))
        .collect();
    assert!(watched.iter().any(|(c, _)| c.pid == shell));
    let status = app
        .wait_exit(Duration::from_secs(15))
        .expect("dolfterm did not end after the UI panic");
    assert_eq!(status.code(), Some(101), "{status:?}");
    for (child, process) in &watched {
        assert!(
            process.wait_exit(Duration::from_secs(2)),
            "{child:?} outlived the panicked app"
        );
    }
}

/// Reads `file` once it holds a complete line (the shell writes it asynchronously).
fn wait_line(file: &std::path::Path, timeout: Duration) -> Option<String> {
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

#[test]
fn shell_starts_in_the_configured_directory() {
    let dir = tempfile::tempdir().unwrap();
    let start = dir.path().join("start here");
    std::fs::create_dir(&start).unwrap();
    let config = format!("starting_directory = {}\n", common::toml_literal(&start));
    let mut app = Dolfterm::launch_in(dir, &config, &[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    // `cd` with no argument prints the current directory; written relative to it.
    app.type_text(hwnd, "cd> cwd.txt\r");
    let cwd = wait_line(&start.join("cwd.txt"), Duration::from_secs(5));
    assert_eq!(cwd.as_deref(), start.to_str());
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[test]
fn missing_starting_directory_falls_back_to_the_profile() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("does-not-exist");
    let out = dir.path().join("cwd.txt");
    let config = format!("starting_directory = {}\n", common::toml_literal(&missing));
    let mut app = Dolfterm::launch_in(dir, &config, &[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    // Written to an absolute path in the temporary directory, never into the profile.
    app.type_text(hwnd, &format!("cd> \"{}\"\r", out.display()));
    let cwd = wait_line(&out, Duration::from_secs(5)).expect("the shell did not run the command");
    let home = dolf_platform::paths::home_dir().unwrap();
    assert_eq!(Some(cwd.as_str()), home.to_str());
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[test]
fn logs_go_to_the_log_dir() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
    let logs: Vec<_> = std::fs::read_dir(app.log_dir())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        logs.iter().any(|name| name.starts_with("dolfterm")),
        "no log written to --log-dir: {logs:?}"
    );
}

/// Waits up to `timeout` for `path` to exist.
fn wait_file(path: &std::path::Path, timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    while !path.exists() {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
    true
}

#[test]
fn metrics_dir_records_ready_and_metrics() {
    const MARK: &str = "DolfTerm.MetricsMark";
    let metrics = tempfile::tempdir().unwrap();
    let mut app = Dolfterm::launch(&["--metrics-dir", metrics.path().to_str().unwrap()]);
    let hwnd = app.window();
    assert!(
        wait_file(&metrics.path().join("ready"), SHELL_START),
        "no ready file"
    );
    ui_probe::post_registered(hwnd, app.pid, MARK, 0).unwrap();
    thread::sleep(Duration::from_millis(300));
    ui_probe::post_registered(hwnd, app.pid, MARK, 1).unwrap();
    for ch in "xyz".chars() {
        ui_probe::post_char(hwnd, app.pid, ch).unwrap();
        thread::sleep(Duration::from_millis(100));
    }
    thread::sleep(Duration::from_millis(500));
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
    let text = std::fs::read_to_string(metrics.path().join("metrics.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let first = v["first_frame_ms"].as_f64().unwrap();
    assert!(first > 0.0 && first < 30_000.0, "{v}");
    let samples = v["key_latency_ms"].as_array().unwrap();
    assert_eq!(samples.len(), 3, "every echoed key is measured: {v}");
    assert!(samples.iter().all(|s| s.as_f64().unwrap() > 0.0), "{v}");
    assert!(v["presents"].as_u64().unwrap() >= 2, "{v}");
    assert!(v["idle_presents"].as_u64().is_some(), "{v}");
}

#[test]
fn metrics_mark_is_ignored_without_metrics_dir() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    for mark in [0, 1, 0, 1] {
        ui_probe::post_registered(hwnd, app.pid, "DolfTerm.MetricsMark", mark).unwrap();
    }
    thread::sleep(Duration::from_millis(300));
    assert!(app.is_running());
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
    // Only the test's own files are in the app's directory: no metrics were written anywhere
    // (and nothing saved `state.toml`, whose folder stays empty).
    let dir = app.log_dir().parent().unwrap().to_path_buf();
    let mut names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["config.toml", "logs", "state"]);
    assert_eq!(std::fs::read_dir(dir.join("state")).unwrap().count(), 0);
}

// Selection, clipboard, paste and scrolling. These run with `--test-host-dir` (debug builds
// only): the clipboard and the dialogs are files in the host directory, so the user's clipboard
// is never read or written and no dialog is shown. Input is posted to the app's own window
// (never `SendInput`), and nothing takes the focus.

/// Waits until the shell runs a typed command. The shell process exists a little before the app
/// has taken over its session, and a paste before that is ignored (typed keys are kept).
#[cfg(debug_assertions)]
fn wait_shell_ready(app: &Dolfterm, hwnd: isize) {
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, "title DOLFREADY\r");
    let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "DOLFREADY");
    assert!(title.is_ok(), "the shell did not answer: {title:?}");
}

/// The text of `name` in the test host directory, waiting up to `timeout` for `pred` to hold.
#[cfg(debug_assertions)]
fn wait_host_file(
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

#[cfg(debug_assertions)]
#[test]
fn triple_click_copies_the_line() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, "cls&echo DOLFMARK\r");
    let at = Dolfterm::first_cell(hwnd);
    let clip = app.host_dir().join("clipboard.txt");
    // Until the shell has cleared the screen, row 0 holds something else: try again.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let copied = loop {
        for _ in 0..3 {
            app.left_click(hwnd, at);
        }
        thread::sleep(Duration::from_millis(250));
        let text = std::fs::read_to_string(&clip).ok();
        if text.as_deref() == Some("DOLFMARK") || std::time::Instant::now() >= deadline {
            break text;
        }
    };
    assert_eq!(copied.as_deref(), Some("DOLFMARK"));
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn right_click_pastes_a_single_line() {
    let mut app = Dolfterm::launch_with_test_host(Some("title DOLFPASTE"));
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.right_click(hwnd, Dolfterm::first_cell(hwnd));
    // A line without a line break is pasted at once and runs only on Enter.
    app.type_text(hwnd, "\r");
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFPASTE");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert!(
        !app.host_dir().join("dialogs.log").exists(),
        "a single line needs no confirmation"
    );
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn multiline_paste_asks_and_cancel_sends_nothing() {
    let mut app = Dolfterm::launch_with_test_host(Some("title DOLFA\r\ntitle DOLFB\r\n"));
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let at = Dolfterm::first_cell(hwnd);
    // No `confirm-answer` file: the test host answers Cancel.
    app.right_click(hwnd, at);
    let log = wait_host_file(&app, "dialogs.log", Duration::from_secs(5), |t| {
        t == Some("confirm 2\n")
    });
    assert!(log.is_ok(), "dialogs.log: {log:?}");
    thread::sleep(Duration::from_secs(1));
    let title = ui_probe::window_text(hwnd);
    assert!(
        !title.contains("DOLFA") && !title.contains("DOLFB"),
        "a cancelled paste reached the shell: {title}"
    );
    std::fs::write(app.host_dir().join("confirm-answer"), "yes").unwrap();
    app.right_click(hwnd, at);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFB");
    assert!(title.is_ok(), "title stayed {title:?}");
    let log = std::fs::read_to_string(app.host_dir().join("dialogs.log")).unwrap();
    assert_eq!(log, "confirm 2\nconfirm 2\n");
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn paste_of_unavailable_clipboard_does_nothing() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let at = Dolfterm::first_cell(hwnd);
    // No clipboard text at all, then text that cannot be read (not UTF-8).
    app.right_click(hwnd, at);
    thread::sleep(Duration::from_millis(500));
    std::fs::write(app.host_dir().join("clipboard.txt"), [0xFF, 0xFE, 0x0D]).unwrap();
    app.right_click(hwnd, at);
    thread::sleep(Duration::from_millis(500));
    assert!(app.is_running());
    assert!(!app.host_dir().join("dialogs.log").exists());
    // The app still takes input.
    app.type_text(hwnd, "title DOLFALIVE\r");
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFALIVE");
    assert!(title.is_ok(), "title stayed {title:?}");
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn wheel_scrolls_the_history_and_typing_snaps_back() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, "for /l %i in (1,1,200) do @echo %i\r");
    let live = app
        .wait_stable_capture(hwnd, Duration::from_millis(700), Duration::from_secs(15))
        .expect("the output did not settle");
    app.wheel(hwnd, 120);
    let scrolled = app
        .wait_capture_other_than(hwnd, &live, Duration::from_secs(3))
        .expect("the wheel did not scroll the view");
    let scrolled = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(3))
        .unwrap_or(scrolled);
    // The letter is echoed on the prompt line, below the scrolled view: only a snap back to the
    // live screen makes it visible.
    app.type_text(hwnd, "x");
    assert!(
        app.wait_capture_change(hwnd, &scrolled, Duration::from_secs(3)),
        "typing did not bring the live screen back"
    );
    app.type_text(hwnd, "\rexit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

/// Posts each character of `text` as a key press and release of its own virtual key (letters,
/// digits and space; `'\r'` is Enter), the way a keyboard would send it.
fn type_keys(app: &Dolfterm, hwnd: isize, text: &str) {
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

/// `ConPTY` asks for win32-input-mode (`CSI ? 9001 h`) as it starts, so typing reaches cmd as
/// win32 key records. Each posted key-down carries its character, and the `WM_CHAR` that
/// follows it must not be sent again: a doubled letter would change the title.
#[test]
fn win32_mode_typing_reaches_the_shell() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    // Characters without a key of their own (as an IME or Alt+numpad sends them), then keys.
    // A posted key's WM_CHAR arrives after its WM_KEYUP and is dropped as the key's own.
    app.type_text(hwnd, "title DOLFREADY\r");
    let ready = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "DOLFREADY");
    assert!(ready.is_ok(), "the shell did not answer: {ready:?}");
    // A posted key's character comes from the real keyboard state, so Caps Lock (which the test
    // must never toggle) may upper-case it. cmd takes `title` and `exit` in either case, and a
    // doubled or lost key still changes the title whatever its case.
    type_keys(&app, hwnd, "title dolfw32\r");
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| {
        t.eq_ignore_ascii_case("dolfw32")
    });
    assert!(title.is_ok(), "title stayed {title:?}");
    type_keys(&app, hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
    // The keys went the win32 way: the app saw the mode (the log holds no typed text).
    let log = app.log_text();
    assert!(
        log.contains("keyboard mode changed") && log.contains("win32=true"),
        "win32-input-mode was never used"
    );
    assert!(
        !log.to_ascii_lowercase().contains("dolfw32"),
        "typed text reached the log"
    );
}

#[test]
/// The bench's sequence: plain text, a posted Escape, then text with no key of its own. The
/// Escape's own `WM_CHAR` must be dropped, and the text after it must reach the shell.
fn text_after_a_posted_key_reaches_the_shell() {
    let app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    app.type_text(hwnd, "title READY\r");
    let ready = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "READY");
    assert!(ready.is_ok(), "shell did not answer: {ready:?}");
    for _ in 0..20 {
        app.type_text(hwnd, "x");
        std::thread::sleep(Duration::from_millis(40));
    }
    ui_probe::post_key(hwnd, app.pid, 0x1B).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    app.type_text(hwnd, "title BENCH\r");
    let t = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "BENCH");
    assert!(
        t.is_ok(),
        "text after Escape was dropped: title stayed {t:?}"
    );
}

#[test]
fn exe_window_has_the_app_icon() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(ui_probe::window_icon(hwnd, app.pid).unwrap());
    // A foreign owner is refused before anything is sent.
    assert!(matches!(
        ui_probe::window_icon(hwnd, std::process::id()),
        Err(PlatformError::WindowNotOwned { .. })
    ));
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
}

// Tabs. The tab shortcuts cannot be posted (the modifiers are read with `GetKeyState`, which a
// post does not change), so these use the debug-only `"DolfTerm.TestCommand"` hook, which the app
// honours only with `--test-host-dir`.

/// Waits until the shell of the active tab runs a typed command: its title becomes `title`.
#[cfg(debug_assertions)]
fn wait_tab_ready(app: &Dolfterm, hwnd: isize, title: &str) {
    app.type_text(hwnd, &format!("title {title}\r"));
    let got = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == title);
    assert!(got.is_ok(), "the shell of the tab did not answer: {got:?}");
}

#[cfg(debug_assertions)]
#[test]
fn new_tab_command_starts_a_second_shell() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    // The new tab is active: the first one's title is no longer shown.
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t != "DOLFREADY");
    assert!(title.is_ok(), "title stayed {title:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    let status = app
        .wait_exit(Duration::from_secs(8))
        .expect("no exit after WM_CLOSE");
    assert_eq!(status.code(), Some(0));
}

#[test]
fn test_command_is_ignored_without_test_host() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    for cmd in [NEW_TAB, NEW_TAB, NEXT_TAB, CLOSE_TAB] {
        app.tab_command(hwnd, cmd);
    }
    // Nothing is expected to happen, so there is no event to wait for: give a second shell
    // time to appear.
    thread::sleep(Duration::from_secs(2));
    assert_eq!(app.count_children("cmd.exe"), 1);
    assert!(app.is_running(), "a test command closed the app");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn exit_in_one_tab_keeps_the_others() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "DOLFTWO");
    app.type_text(hwnd, "exit\r");
    assert_eq!(
        app.wait_children("cmd.exe", 1, Duration::from_secs(8)),
        Ok(())
    );
    // The first tab is active again, and the app still runs.
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert!(app.is_running());
    app.type_text(hwnd, "exit\r");
    let status = app
        .wait_exit(Duration::from_secs(8))
        .expect("the app did not exit with its last tab");
    assert_eq!(status.code(), Some(0));
}

#[cfg(debug_assertions)]
#[test]
fn window_title_follows_the_active_tab() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    wait_tab_ready(&app, hwnd, "uno");
    assert_eq!(ui_probe::window_text(hwnd), "uno — DolfTerm");
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "dos");
    app.tab_command(hwnd, NEXT_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "uno");
    assert!(title.is_ok(), "NextTab: title stayed {title:?}");
    assert!(ui_probe::window_text(hwnd).contains("uno"));
    app.tab_command(hwnd, PREV_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "dos");
    assert!(title.is_ok(), "PrevTab: title stayed {title:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn background_tab_output_is_acknowledged() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    // Plenty of output from the first tab, most of it while it is in the background; the file
    // shows that its shell went on to the end meanwhile.
    let done = app.work_dir().join("bg-done.txt");
    app.type_text(
        hwnd,
        "(for /l %i in (1,1,3000) do @echo %i)&echo finished>bg-done.txt\r",
    );
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "DOLFTWO");
    let finished = wait_line(&done, Duration::from_secs(30));
    assert_eq!(
        finished.as_deref(),
        Some("finished"),
        "the background tab stalled"
    );
    app.tab_command(hwnd, PREV_TAB);
    app.type_text(hwnd, "title fin\r");
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(10), |t| t == "fin");
    assert!(title.is_ok(), "title stayed {title:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn close_tab_command_closes_only_the_active() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "DOLFTWO");
    app.tab_command(hwnd, CLOSE_TAB);
    assert_eq!(
        app.wait_children("cmd.exe", 1, Duration::from_secs(8)),
        Ok(())
    );
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert!(app.is_running(), "closing one tab closed the window");
    // Closing the last tab closes the window.
    app.tab_command(hwnd, CLOSE_TAB);
    let status = app
        .wait_exit(Duration::from_secs(8))
        .expect("closing the last tab did not close the window");
    assert_eq!(status.code(), Some(0));
}

// The window chrome: title bar, tabs and sidebar drawn around the terminal, and the mouse routed
// between them. Clicks are posted to the app's own window; nothing takes the focus.

/// The colour (`0xRRGGBB`) of the client pixel `p` in `shot`.
fn pixel(shot: &ui_probe::Capture, p: (i32, i32)) -> u32 {
    let column = usize::try_from(p.0).unwrap();
    let row = usize::try_from(p.1).unwrap();
    let at = (row * shot.width as usize + column) * 4;
    let bgra = &shot.bgra[at..at + 4];
    (u32::from(bgra[2]) << 16) | (u32::from(bgra[1]) << 8) | u32::from(bgra[0])
}

/// Whether the colours `a` and `b` (`0xRRGGBB`) differ by at most 2 on every channel.
fn near_color(a: u32, b: u32) -> bool {
    (0..3).all(|k| ((a >> (8 * k)) & 0xFF).abs_diff((b >> (8 * k)) & 0xFF) <= 2)
}

/// Whether any pixel inside the client rectangle `r` (DIPs) differs between `a` and `b`.
fn changed_inside(hwnd: isize, a: &ui_probe::Capture, b: &ui_probe::Capture, r: RectF) -> bool {
    let s = common::scale(hwnd);
    let (x0, y0) = (common::px(r.x * s), common::px(r.y * s));
    let x1 = common::px((r.x + r.w) * s).min(i32::try_from(a.width).unwrap());
    let y1 = common::px((r.y + r.h) * s).min(i32::try_from(a.height).unwrap());
    (y0..y1).any(|y| (x0..x1).any(|x| pixel(a, (x, y)) != pixel(b, (x, y))))
}

#[test]
fn chrome_is_drawn_around_the_terminal() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    let before = app
        .wait_stable_capture(hwnd, Duration::from_millis(500), Duration::from_secs(10))
        .expect("the window did not settle");
    let l = app.chrome(hwnd, 1, true);
    let s = common::scale(hwnd);
    // Just right of the sidebar separator, near the top: the fill of the active tab, which the
    // terminal (black) never draws.
    let tab = (common::px(SIDEBAR_W * s) + 1, 10);
    assert!(
        near_color(pixel(&before, tab), TAB_ACTIVE.0),
        "{:06x}",
        pixel(&before, tab)
    );
    // The New session button of the sidebar.
    let parts = l.sidebar_parts.expect("the sidebar starts open");
    let button = (
        common::px((parts.new_session.x + 4.0) * s),
        common::px((parts.new_session.y + parts.new_session.h / 2.0) * s),
    );
    assert!(
        near_color(pixel(&before, button), SURFACE_2.0),
        "{:06x}",
        pixel(&before, button)
    );
    // The prompt is drawn in the pane: typing changes it there, and only there.
    app.type_text(hwnd, "echo x");
    let after = app
        .wait_capture_other_than(hwnd, &before, Duration::from_secs(5))
        .expect("typing changed nothing");
    let after = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(5))
        .unwrap_or(after);
    assert!(changed_inside(hwnd, &before, &after, l.pane));
    let sidebar = l.sidebar.expect("the sidebar starts open");
    assert!(
        !changed_inside(hwnd, &before, &after, sidebar),
        "the terminal drew over the sidebar"
    );
    app.type_text(hwnd, "\rexit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

// Open terminal saves state.toml: only with the test host, which keeps it in its directory.
#[cfg(debug_assertions)]
#[test]
fn clicking_plus_opens_a_tab() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    let l = app.chrome(hwnd, 1, true);
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, l.new_tab));
    // `+` opens the New session view (E9), which starts no shell by itself.
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "New session");
    assert!(title.is_ok(), "{title:?}");
    assert_eq!(app.count_children("cmd.exe"), 1);
    let view = app.new_session_points(hwnd, 2);
    app.chrome_click(hwnd, view.open_terminal);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[test]
fn unfocused_click_on_plus_opens_nothing() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    let l = app.chrome(hwnd, 1, true);
    let plus = Dolfterm::center_px(hwnd, l.new_tab);
    // As if the window were in the background (security rule S20): the click is refused.
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_click(hwnd, plus);
    thread::sleep(Duration::from_millis(1500));
    assert_ne!(
        common::tab_title(&ui_probe::window_text(hwnd)),
        "New session",
        "an unfocused click opened a tab"
    );
    // The same click with the focus opens one, so the focus was what refused it.
    app.chrome_click(hwnd, plus);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "New session");
    assert!(title.is_ok(), "{title:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

/// Opens a second tab with `+` and Open terminal; the first is titled `uno` and the second
/// `dos`. Needs the test host (Open terminal saves state.toml).
#[cfg(debug_assertions)]
fn two_titled_tabs(app: &Dolfterm, hwnd: isize) {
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

#[cfg(debug_assertions)]
#[test]
fn clicking_a_tab_activates_it() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_titled_tabs(&app, hwnd);
    let l = app.chrome(hwnd, 2, true);
    // The left half: a hovered tab shows its close square on the right.
    let first = RectF {
        w: l.tabs[0].w / 2.0,
        ..l.tabs[0]
    };
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, first));
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "uno");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert_eq!(app.count_children("cmd.exe"), 2);
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn clicking_tab_close_closes_it() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_titled_tabs(&app, hwnd);
    let l = app.chrome(hwnd, 2, true);
    // The active tab (the second) shows its close glyph.
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, l.tab_close[1]));
    assert_eq!(
        app.wait_children("cmd.exe", 1, Duration::from_secs(8)),
        Ok(())
    );
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "uno");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert!(app.is_running());
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

/// Runs `select` (posts to the app) until the test host's clipboard satisfies `ok`, for up to
/// 5 s; returns the last clipboard text.
#[cfg(debug_assertions)]
fn select_until(
    app: &Dolfterm,
    select: impl Fn(),
    ok: impl Fn(Option<&str>) -> bool,
) -> Option<String> {
    let clip = app.host_dir().join("clipboard.txt");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        select();
        thread::sleep(Duration::from_millis(250));
        let text = std::fs::read_to_string(&clip).ok();
        if ok(text.as_deref()) || std::time::Instant::now() >= deadline {
            return text;
        }
    }
}

#[cfg(debug_assertions)]
#[test]
fn sidebar_toggle_moves_the_pane() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let l = app.chrome(hwnd, 1, true);
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, l.sidebar_toggle));
    app.type_text(hwnd, "cls&echo DOLFMARK\r");
    // With the sidebar closed, the first cell is where the sidebar was.
    let at = Dolfterm::first_cell_with(hwnd, false);
    let copied = select_until(
        &app,
        || {
            for _ in 0..3 {
                app.left_click(hwnd, at);
            }
        },
        |t| t == Some("DOLFMARK"),
    );
    assert_eq!(copied.as_deref(), Some("DOLFMARK"));
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn drag_from_pane_into_chrome_keeps_selecting() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.type_text(hwnd, "cls&echo DOLFMARK\r");
    let at = Dolfterm::first_cell(hwnd);
    // Above the pane, in the title bar, over the active tab.
    let bar = (at.0 + 120, 10);
    let copied = select_until(
        &app,
        || {
            app.left_down(hwnd, at);
            app.mouse_move(hwnd, (at.0 + 40, at.1), common::MK_LBUTTON);
            app.mouse_move(hwnd, bar, common::MK_LBUTTON);
            app.left_up(hwnd, bar);
        },
        |t| t.is_some_and(|t| !t.is_empty()),
    );
    assert!(
        copied.as_deref().is_some_and(|t| !t.is_empty()),
        "{copied:?}"
    );
    // The release over the tab was the drag's, not a click on the chrome.
    assert_eq!(app.count_children("cmd.exe"), 1);
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[test]
fn caption_buttons_hit_test_through_the_app() {
    const HTCAPTION: u32 = 2;
    const HTMAXBUTTON: u32 = 9;
    const HTCLOSE: u32 = 20;
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    let l = app.chrome(hwnd, 1, true);
    let hit = |r: RectF| {
        let p = ui_probe::client_to_screen(hwnd, app.pid, Dolfterm::center_px(hwnd, r)).unwrap();
        ui_probe::nc_hit_test(hwnd, app.pid, p).unwrap()
    };
    assert_eq!(hit(l.caption[1]), HTMAXBUTTON);
    assert_eq!(hit(l.caption[2]), HTCLOSE);
    // The free space between the new-tab button and the right icons drags the window.
    let free = RectF {
        x: l.new_tab.x + l.new_tab.w + 20.0,
        w: 4.0,
        ..l.new_tab
    };
    assert_eq!(hit(free), HTCAPTION);
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
}

#[test]
fn hover_does_not_redraw_when_unchanged() {
    const MARK: &str = "DolfTerm.MetricsMark";
    let metrics = tempfile::tempdir().unwrap();
    let mut app = Dolfterm::launch(&["--metrics-dir", metrics.path().to_str().unwrap()]);
    let hwnd = app.window();
    assert!(
        wait_file(&metrics.path().join("ready"), SHELL_START),
        "no ready file"
    );
    app.wait_stable_capture(hwnd, Duration::from_millis(700), Duration::from_secs(10))
        .expect("the window did not settle");
    let tab = app.chrome(hwnd, 1, true).tabs[0];
    ui_probe::post_registered(hwnd, app.pid, MARK, 0).unwrap();
    for i in 0..20_u8 {
        // Over the left half of the tab, away from its close square: the same element.
        let x = tab.x + 6.0 + 4.0 * f32::from(i);
        let at = Dolfterm::center_px(hwnd, RectF { x, w: 0.0, ..tab });
        app.mouse_move(hwnd, at, 0);
    }
    thread::sleep(Duration::from_millis(500));
    ui_probe::post_registered(hwnd, app.pid, MARK, 1).unwrap();
    thread::sleep(Duration::from_millis(100));
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
    let text = std::fs::read_to_string(metrics.path().join("metrics.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let presents = v["idle_presents"].as_u64().unwrap();
    assert!(
        presents <= 1,
        "{presents} presents for one hover change: {v}"
    );
}

// The New session view (3.4): `+` opens it, Open terminal replaces it with a terminal tab in the
// chosen folder. The folder picker of the test host answers from `pick-folder.txt`, and
// state.toml lives in the test host's directory, never in the user's.

/// Opens the New session view with a click on `+` (one tab open) and waits for it.
#[cfg(debug_assertions)]
fn open_new_session_view(app: &Dolfterm, hwnd: isize) {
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
fn pick_folder_in_view(app: &Dolfterm, hwnd: isize, folder: &std::path::Path) {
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

#[cfg(debug_assertions)]
#[test]
fn plus_opens_new_session_and_open_terminal_starts_a_shell() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let picked = tempfile::tempdir().unwrap();
    std::fs::write(picked.path().join("marker.txt"), "x").unwrap();
    open_new_session_view(&app, hwnd);
    assert_eq!(app.count_children("cmd.exe"), 1, "the view started a shell");
    pick_folder_in_view(&app, hwnd, picked.path());
    app.chrome_click(hwnd, app.new_session_points(hwnd, 2).open_terminal);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    // The new terminal runs in the picked folder.
    app.type_text(hwnd, "if exist marker.txt title OK\r");
    let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "OK");
    assert!(
        title.is_ok(),
        "the shell is not in the picked folder: {title:?}"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn open_terminal_in_a_vanished_folder_uses_the_fallback() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let parent = tempfile::tempdir().unwrap();
    let gone = parent.path().join("gone");
    std::fs::create_dir(&gone).unwrap();
    open_new_session_view(&app, hwnd);
    pick_folder_in_view(&app, hwnd, &gone);
    // The picker really ran (the fallback below must not come from a click that did nothing).
    let picked = wait_host_file(&app, "dialogs.log", Duration::from_secs(5), |t| {
        t.is_some_and(|t| t.lines().any(|l| l == "pick"))
    });
    assert!(picked.is_ok(), "the folder picker did not run: {picked:?}");
    std::fs::remove_dir(&gone).unwrap();
    app.chrome_click(hwnd, app.new_session_points(hwnd, 2).open_terminal);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    assert!(app.is_running());
    // The shell fell back to the configured starting directory (the launch directory).
    let out = app.work_dir().join("fallback-cwd.txt");
    app.type_text(hwnd, &format!("cd> \"{}\"\r", out.display()));
    let cwd = wait_line(&out, SHELL_START).expect("the new shell did not run the command");
    assert_eq!(Some(cwd.as_str()), app.work_dir().to_str());
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn keys_in_a_view_tab_never_reach_a_session() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.type_text(hwnd, "title before\r");
    let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "before");
    assert!(title.is_ok(), "{title:?}");
    app.tab_command(hwnd, NEW_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "New session");
    assert!(title.is_ok(), "{title:?}");
    // Typed text and a key with the view active: had they reached the first tab's shell, it
    // would have created leak.txt and changed its title.
    app.type_text(hwnd, "echo leak>leak.txt&title leak\r");
    ui_probe::post_key(hwnd, app.pid, u16::from(b'A')).unwrap();
    // A shell command that would leak runs within a second; give it time.
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(app.count_children("cmd.exe"), 1);
    app.tab_command(hwnd, PREV_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "before");
    assert!(title.is_ok(), "the first tab's title changed: {title:?}");
    app.type_text(hwnd, "title ok\r");
    let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "ok");
    assert!(title.is_ok(), "{title:?}");
    assert!(
        !app.work_dir().join("leak.txt").exists(),
        "keys typed in the view reached the shell"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn state_is_saved_after_open_terminal() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let picked = tempfile::tempdir().unwrap();
    open_new_session_view(&app, hwnd);
    pick_folder_in_view(&app, hwnd, picked.path());
    app.chrome_click(hwnd, app.new_session_points(hwnd, 2).open_terminal);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    let names: Vec<&str> = dolf_ui::AGENTS.iter().map(|(name, _)| *name).collect();
    let saved = wait_host_file(&app, "state.toml", Duration::from_secs(5), |t| {
        t.and_then(|t| dolf_config::state::State::from_toml_str(t, &names).ok())
            .is_some_and(|s| s.recent_folders.first().map(PathBuf::as_path) == Some(picked.path()))
    });
    assert!(saved.is_ok(), "state.toml: {saved:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn escape_back_to_a_terminal_sends_nothing_to_its_shell() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    // A partial command line that Esc must leave intact. Note: cmd behind ConPTY shows no
    // visible effect for a stray ESC byte (checked with the swallow removed), so the key-level
    // guarantee is unit-tested too (`views::tests::escape_back_to_a_terminal_swallows_its_char`);
    // this test covers the rest of the path: the view closes and the first tab gets the line.
    app.type_text(hwnd, "title ESCO");
    app.tab_command(hwnd, NEW_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "New session");
    assert!(title.is_ok(), "{title:?}");
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    ui_probe::post_key(hwnd, app.pid, common::VK_ESCAPE).unwrap();
    // Esc closed the view: the first tab is active again, its line still pending.
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "{title:?}");
    app.type_text(hwnd, "[DK\r");
    let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "ESCO[DK");
    assert!(
        title.is_ok(),
        "the line was erased: Esc reached the shell ({title:?})"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn enter_opens_a_terminal_without_typing_into_it() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "ENTEROK");
    // Copy the screen from the first cell down: a carriage return that reached the new shell
    // would have printed a bare prompt before the `title ENTEROK` line.
    let at = Dolfterm::first_cell(hwnd);
    let below = (at.0 + 600, at.1 + 400);
    let copied = select_until(
        &app,
        || {
            app.left_down(hwnd, at);
            app.mouse_move(hwnd, (at.0 + 40, at.1 + 40), common::MK_LBUTTON);
            app.mouse_move(hwnd, below, common::MK_LBUTTON);
            app.left_up(hwnd, below);
        },
        |t| t.is_some_and(|t| t.contains("title ENTEROK")),
    )
    .unwrap_or_default();
    let first_prompt = copied
        .lines()
        .find(|l| l.contains(":\\") && l.contains('>'));
    assert!(
        first_prompt.is_some_and(|l| l.trim_end().ends_with(">title ENTEROK")),
        "the new shell got input before the test typed: {copied:?}"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn unfocused_click_on_folder_opens_no_picker() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let picked = tempfile::tempdir().unwrap();
    app.set_picked_folder(picked.path());
    open_new_session_view(&app, hwnd);
    let folder = app.new_session_points(hwnd, 2).folder;
    // As if the window were in the background (S20/S22): the click is refused.
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_click(hwnd, folder);
    thread::sleep(Duration::from_millis(1500));
    let log = std::fs::read_to_string(app.host_dir().join("dialogs.log")).unwrap_or_default();
    assert!(
        !log.lines().any(|l| l == "pick"),
        "an unfocused click opened the picker"
    );
    // The same click with the focus opens it.
    app.chrome_click(hwnd, folder);
    let log = wait_host_file(&app, "dialogs.log", Duration::from_secs(5), |t| {
        t.is_some_and(|t| t.lines().any(|l| l == "pick"))
    });
    assert!(
        log.is_ok(),
        "a focused click did not open the picker: {log:?}"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

// Agent usage: the title bar's chart icon opens the one Agent usage tab. Real runs show the
// empty state; the sample data exists only in debug builds with `--dev-usage-fixture` (S24).

/// How many 3 x 3 blocks of solid `OUTPUT_BAR` colour `shot` has inside the DIP rectangle `r`:
/// the output bars of TOKENS BY DAY (text in that colour is too thin for a solid block).
fn output_bar_blocks(hwnd: isize, shot: &ui_probe::Capture, r: RectF) -> usize {
    let s = common::scale(hwnd);
    let (x0, y0) = (common::px(r.x * s), common::px(r.y * s));
    let x1 = common::px((r.x + r.w) * s).min(i32::try_from(shot.width).unwrap()) - 2;
    let y1 = common::px((r.y + r.h) * s).min(i32::try_from(shot.height).unwrap()) - 2;
    let bar = |p| near_color(pixel(shot, p), OUTPUT_BAR.0);
    (y0..y1)
        .flat_map(|y| (x0..x1).map(move |x| (x, y)))
        .filter(|&(x, y)| (0..3).all(|dy| (0..3).all(|dx| bar((x + dx, y + dy)))))
        .count()
}

/// Clicks the title bar's Agent usage icon (`tabs` tabs open) and waits for its tab; returns the
/// settled capture.
#[cfg(debug_assertions)]
fn open_usage_view(app: &Dolfterm, hwnd: isize, tabs: usize) -> ui_probe::Capture {
    let icon = app.chrome(hwnd, tabs, true).right_icons[0];
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, icon));
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "Agent usage");
    assert!(title.is_ok(), "the Agent usage tab did not open: {title:?}");
    app.wait_stable_capture(hwnd, Duration::from_millis(500), Duration::from_secs(10))
        .expect("the Agent usage view did not settle")
}

#[cfg(debug_assertions)]
#[test]
fn usage_view_shows_the_empty_state_in_real_runs() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let terminal = app
        .wait_stable_capture(hwnd, Duration::from_millis(500), Duration::from_secs(10))
        .expect("the window did not settle");
    let icon = app.chrome(hwnd, 1, true).right_icons[0];
    // As if the window were in the background (S20): the click opens nothing.
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_click(hwnd, Dolfterm::center_px(hwnd, icon));
    thread::sleep(Duration::from_millis(1000));
    assert_eq!(
        common::tab_title(&ui_probe::window_text(hwnd)),
        "DOLFREADY",
        "an unfocused click opened Agent usage"
    );
    let usage = open_usage_view(&app, hwnd, 1);
    let pane = app.chrome(hwnd, 2, true).pane;
    assert!(
        changed_inside(hwnd, &terminal, &usage, pane),
        "the pane still shows the terminal"
    );
    assert_eq!(
        output_bar_blocks(hwnd, &usage, pane),
        0,
        "the empty state drew output bars"
    );
    // Clicking the icon again activates the same tab: still two tabs, so closing one leaves the
    // window open.
    app.tab_command(hwnd, PREV_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "{title:?}");
    open_usage_view(&app, hwnd, 2);
    app.tab_command(hwnd, CLOSE_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "{title:?}");
    assert!(app.is_running(), "a second Agent usage tab was opened");
    app.tab_command(hwnd, CLOSE_TAB);
    assert!(
        app.wait_exit(Duration::from_secs(8)).is_some(),
        "more than one tab was left"
    );
}

#[cfg(debug_assertions)]
#[test]
fn usage_view_with_fixture_draws_data() {
    let mut app = Dolfterm::launch_with_test_host_and(None, &["--dev-usage-fixture"]);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let usage = open_usage_view(&app, hwnd, 1);
    let l = app.chrome(hwnd, 2, true);
    assert!(
        output_bar_blocks(hwnd, &usage, l.pane) > 20,
        "no output bars in the pane"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

/// A Claude Code response of now, as its log has it, with `output` tokens written.
#[cfg(debug_assertions)]
fn claude_log(id: &str, output: u64) -> String {
    // The start of the current UTC day: always past, and within the 7 days the view starts with.
    let now = std::time::SystemTime::now();
    let secs = now.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let mut day = i32::try_from(secs / 86_400).unwrap();
    let (month, of_month) = dolf_usage::month_and_day(day);
    let mut year = 1970;
    loop {
        // Right until 2100.
        let length = if year % 4 == 0 { 366 } else { 365 };
        if day < length {
            break;
        }
        day -= length;
        year += 1;
    }
    format!(
        r#"{{"message":{{"model":"claude-opus-5-6","id":"{id}","role":"assistant","content":[],"usage":{{"input_tokens":1000,"output_tokens":{output}}}}},"requestId":"r","type":"assistant","timestamp":"{year}-{month:02}-{of_month:02}T00:00:01Z"}}"#
    )
}

#[cfg(debug_assertions)]
#[test]
fn usage_view_shows_what_the_agents_logs_say() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    // The home of the test, never the user's.
    let project = app.host_dir().join(r"home\.claude\projects\secret-project");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("one.jsonl"), claude_log("a", 500)).unwrap();
    let usage = open_usage_view(&app, hwnd, 1);
    let pane = app.chrome(hwnd, 2, true).pane;
    assert!(
        output_bar_blocks(hwnd, &usage, pane) > 20,
        "no output bars in the pane"
    );
    // F5 reads what was written since.
    std::fs::write(project.join("two.jsonl"), claude_log("b", 90_000)).unwrap();
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    ui_probe::post_key(hwnd, app.pid, common::VK_F5).unwrap();
    assert!(
        app.wait_capture_change(hwnd, &usage, Duration::from_secs(5)),
        "F5 did not read the logs again"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    // The sums are kept beside the test's state, and neither they nor the log tell the project,
    // the file or the model.
    let kept = std::fs::read_to_string(app.host_dir().join("usage.json")).unwrap();
    assert!(!kept.contains("secret") && !kept.contains("one.jsonl"));
    let log = app.log_text();
    assert!(
        log.contains("agent logs read"),
        "the reading was not logged"
    );
    assert!(!log.contains("secret-project") && !log.contains("claude-opus"));
}

#[cfg(debug_assertions)]
#[test]
fn agent_usage_can_be_turned_off() {
    let dir = tempfile::tempdir().unwrap();
    let host = dir.path().join("host");
    let project = host.join(r"home\.claude\projects\p");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("one.jsonl"), claude_log("a", 500)).unwrap();
    let host = host.to_str().unwrap().to_owned();
    let mut app = Dolfterm::launch_in(
        dir,
        "agent_usage = false\n",
        &["--test-host-dir", host.as_str()],
    );
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let usage = open_usage_view(&app, hwnd, 1);
    let pane = app.chrome(hwnd, 2, true).pane;
    assert_eq!(output_bar_blocks(hwnd, &usage, pane), 0);
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    assert!(!app.host_dir().join("usage.json").exists());
    assert!(!app.log_text().contains("agent logs read"));
}

#[cfg(debug_assertions)]
#[test]
fn escape_closes_the_usage_tab() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    open_usage_view(&app, hwnd, 1);
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    ui_probe::post_key(hwnd, app.pid, common::VK_ESCAPE).unwrap();
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "Esc did not close Agent usage: {title:?}");
    // One tab is left: closing it closes the window.
    app.tab_command(hwnd, CLOSE_TAB);
    assert!(
        app.wait_exit(Duration::from_secs(8)).is_some(),
        "the Agent usage tab is still open"
    );
}

#[cfg(debug_assertions)]
#[test]
fn escape_on_a_lone_view_keeps_the_window() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    open_usage_view(&app, hwnd, 1);
    // Close the terminal tab: Agent usage is the only tab left.
    app.tab_command(hwnd, PREV_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "DOLFREADY");
    assert!(title.is_ok(), "{title:?}");
    app.tab_command(hwnd, CLOSE_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "Agent usage");
    assert!(title.is_ok(), "{title:?}");
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    ui_probe::post_key(hwnd, app.pid, common::VK_ESCAPE).unwrap();
    assert!(
        app.wait_exit(Duration::from_millis(1500)).is_none(),
        "Esc on the only tab quit DolfTerm"
    );
    assert_eq!(
        common::tab_title(&ui_probe::window_text(hwnd)),
        "Agent usage"
    );
    // Closing the tab itself still closes the window.
    app.tab_command(hwnd, CLOSE_TAB);
    assert!(
        app.wait_exit(Duration::from_secs(8)).is_some(),
        "closing the only tab left the window open"
    );
}

#[cfg(debug_assertions)]
#[test]
fn usage_range_click_and_wheel_change_the_view() {
    use dolf_ui::views::usage::{
        Range, UsageLayout, UsageSource, UsageViewState, fixture, view_summary,
    };
    let mut app = Dolfterm::launch_with_test_host_and(None, &["--dev-usage-fixture"]);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let before = open_usage_view(&app, hwnd, 1);
    let pane = app.chrome(hwnd, 2, true).pane;
    let st = UsageViewState {
        range: Range::Days7,
        agent: None,
        hover: None,
        pressed: None,
        scroll: 0.0,
        empty: false,
        source: UsageSource::Read(String::new()),
    };
    let lay = UsageLayout::compute(pane, &view_summary(&fixture(), &st), &st);
    let (_, days30) = lay.segments[1];
    // An unfocused click on the segment changes nothing (S20)...
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_click(hwnd, Dolfterm::center_px(hwnd, days30));
    thread::sleep(Duration::from_millis(800));
    let unfocused = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(5))
        .unwrap();
    // (the press shows; only the range text and data would differ, so compare the KPI row)
    assert!(
        !changed_inside(hwnd, &before, &unfocused, lay.kpis[0]),
        "an unfocused click changed the range"
    );
    // ...a focused one shows 30 days.
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, days30));
    let ranged = app
        .wait_capture_other_than(hwnd, &unfocused, Duration::from_secs(5))
        .expect("the range click changed nothing");
    let ranged = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(5))
        .unwrap_or(ranged);
    assert!(changed_inside(hwnd, &before, &ranged, lay.kpis[0]));
    // The wheel over the pane scrolls the view, even in the background: it is exempt from the
    // focus gate (it only moves the scroll offset; Windows 11 scrolls inactive windows).
    // In the background a click on "All" still does nothing (S20)...
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_click(hwnd, Dolfterm::center_px(hwnd, lay.segments[3].1));
    thread::sleep(Duration::from_millis(800));
    let unfocused = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(5))
        .unwrap();
    assert!(
        !changed_inside(hwnd, &ranged, &unfocused, lay.kpis[0]),
        "an unfocused click changed the range"
    );
    // ...but the wheel scrolls.
    app.wheel(hwnd, -120);
    assert!(
        app.wait_capture_change(hwnd, &unfocused, Duration::from_secs(5)),
        "an unfocused wheel did not scroll"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

// Block and box glyphs (U+2500..U+259F) are drawn by hand so that cells tile without seams.

/// Claude Code's block-art mascot, as it prints it.
const MASCOT: [&str; 3] = [" ▐▛███▜▌", "▝▜█████▛▘", "  ▘▘ ▝▝"];

/// Writes `shot` as a 32-bit top-down BMP (`DOLF_E2E_CAPTURE_DIR` keeps it for a report).
fn write_bmp(path: &std::path::Path, shot: &ui_probe::Capture) {
    let size = u32::try_from(shot.bgra.len()).unwrap();
    let mut out = Vec::with_capacity(54 + shot.bgra.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + size).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&i32::try_from(shot.width).unwrap().to_le_bytes());
    // A negative height: rows top to bottom, as captured.
    out.extend_from_slice(&(-i32::try_from(shot.height).unwrap()).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    for v in [0u32, size, 2835, 2835, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&shot.bgra);
    std::fs::write(path, out).unwrap();
}

#[test]
fn claude_mascot_renders_without_seams() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    let text = MASCOT.join("\r\n") + "\r\n";
    std::fs::write(app.work_dir().join("mascot.txt"), text).unwrap();
    // UTF-8 output code page (on a line of its own: cmd applies it from the next line on),
    // then the mascot at the top of a cleared screen.
    app.type_text(hwnd, "chcp 65001>nul\r");
    app.type_text(hwnd, "cls&type mascot.txt&title DOLFMASCOT\r");
    let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "DOLFMASCOT");
    assert!(title.is_ok(), "the shell did not answer: {title:?}");
    let shot = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(5))
        .expect("the window did not settle");
    if let Some(dir) = std::env::var_os("DOLF_E2E_CAPTURE_DIR") {
        write_bmp(&PathBuf::from(dir).join("claude_mascot.bmp"), &shot);
    }

    let m = dolf_render::TextSystem::new()
        .unwrap()
        .cell_metrics(&dolf_render::FontSpec::terminal(ui_probe::window_dpi(hwnd)))
        .unwrap();
    let (cw, ch) = (common::px(m.width_px), common::px(m.height_px));
    let (first_x, first_y) = Dolfterm::first_cell(hwnd);
    let (x0, y0) = (first_x - 3, first_y - 3);
    // Foreground #e5e5e5 on the dark terminal background.
    let lit = |x: i32, y: i32| (0..3).all(|k| ((pixel(&shot, (x, y)) >> (8 * k)) & 0xFF) >= 0x80);
    // Every pixel of a rectangle (cells, 1 px inside its outer edges: only the seams between
    // its cells matter) is foreground.
    let solid = |xs: std::ops::Range<i32>, ys: std::ops::Range<i32>, what: &str| {
        let holes: Vec<(i32, i32)> = ys
            .flat_map(|y| xs.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| !lit(x, y))
            .collect();
        assert!(
            holes.is_empty(),
            "{what}: {} background pixels, first {:?}",
            holes.len(),
            &holes[..holes.len().min(8)]
        );
    };
    // "███" of row 0 (columns 3-5) over "█████" of row 1: no line between the rows.
    solid(
        x0 + 3 * cw + 1..x0 + 6 * cw - 1,
        y0 + 1..y0 + 2 * ch - 1,
        "rows 0-1, columns 3-5",
    );
    // Row 1, columns 2-6: no line between the columns.
    solid(
        x0 + 2 * cw + 1..x0 + 7 * cw - 1,
        y0 + ch + 1..y0 + 2 * ch - 1,
        "row 1, columns 2-6",
    );
    // The top half of row 0 from the middle of '▐' (column 1) to the middle of '▌' (column 7).
    solid(
        x0 + cw + cw / 2 + 1..x0 + 7 * cw + cw / 2 - 1,
        y0 + 1..y0 + ch / 2 - 1,
        "top of row 0",
    );
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

// Agent status in the sidebar. A fake agent (the `fake_agent` example, built by `cargo test`)
// is copied into the launch directory as `claude.exe` and started from the shell with typed
// text posted to the app's own window: the real Claude Code or Codex never runs. The rows are
// read back with the debug-only test command 5, which writes them to `rows.txt` in the test
// host's folder.

/// `"DolfTerm.TestCommand"` 5: write the sidebar rows to `<host>/rows.txt`.
#[cfg(debug_assertions)]
const DUMP_ROWS: u32 = 5;
/// How long a fake agent may take to be seen: one snapshot window (2 s) plus slack.
#[cfg(debug_assertions)]
const AGENT_SEEN: Duration = Duration::from_secs(8);

/// Copies the `fake_agent` example next to the app's shell as `claude.exe`.
#[cfg(debug_assertions)]
fn install_fake_claude(app: &Dolfterm) {
    assert!(!fake_claude(app).exists());
    let bin = common::exe();
    let fake = bin
        .parent()
        .unwrap()
        .join("examples")
        .join("fake_agent.exe");
    assert!(
        fake.is_file(),
        "{} is missing: run the whole package's tests (`cargo test -p dolf-app`), which build the examples",
        fake.display()
    );
    std::fs::copy(&fake, fake_claude(app)).unwrap();
}

/// Where [`install_fake_claude`] puts the fake agent.
#[cfg(debug_assertions)]
fn fake_claude(app: &Dolfterm) -> PathBuf {
    app.work_dir().join("claude.exe")
}

/// The command line that runs the fake agent with `steps`. Always by its full path: a bare
/// `claude.exe` may find the real Claude Code on `PATH` (cmd skips the current folder when
/// `NoDefaultCurrentDirectoryInExePath` is set), and the real one must never run. The path
/// must be absolute and free of `"` (it would end the quoting) and `%` (cmd expands it).
#[cfg(debug_assertions)]
fn run_fake(app: &Dolfterm, steps: &str) -> String {
    let path = fake_claude(app);
    assert!(path.is_file());
    assert!(path.is_absolute(), "the fake agent path is not absolute");
    let shown = path.display().to_string();
    assert!(
        !shown.contains(['"', '%']),
        "the fake agent path has a quote or a percent sign"
    );
    format!("\"{shown}\" {steps}\r")
}

/// The sidebar rows now, one `tab=<i> logo=<idx|terminal> status=<idle|working|done>
/// pane=<id> focused=<0|1> cols=<n> rows=<n> rect=<x>,<y>,<w>,<h>` each.
#[cfg(debug_assertions)]
fn rows(app: &Dolfterm, hwnd: isize) -> Option<Vec<String>> {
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
fn wait_rows(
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
fn has_row(rows: &[String], tab: usize, logo: &str, status: &str) -> bool {
    let want = format!("tab={tab} logo={logo} status={status} ");
    rows.iter().any(|r| r.starts_with(&want))
}

/// The logo of Claude in the rows: its index in `AGENTS`.
#[cfg(debug_assertions)]
const CLAUDE: &str = "0";

/// Saves the client area as a BMP when `DOLF_E2E_CAPTURE_DIR` is set (for a report).
#[cfg(debug_assertions)]
fn keep_capture(app: &Dolfterm, hwnd: isize, name: &str) {
    if let Some(dir) = std::env::var_os("DOLF_E2E_CAPTURE_DIR") {
        let shot = ui_probe::capture_client(hwnd, app.pid).unwrap();
        write_bmp(&PathBuf::from(dir).join(name), &shot);
    }
}

#[cfg(debug_assertions)]
#[test]
fn fake_claude_with_osc_shows_working_then_done() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    install_fake_claude(&app);
    assert!(has_row(&rows(&app, hwnd).unwrap(), 0, "terminal", "idle"));
    // Seen by a snapshot during the first wait; then the OSC decides: Working through 6 s of
    // silence (twice the calm, with room for a late first sight under load), and Done while it
    // keeps printing.
    app.type_text(
        hwnd,
        &run_fake(
            &app,
            "banner wait:4000 osc:3 wait:6000 osc:0 text:3000 wait:10000",
        ),
    );
    let working = wait_rows(&app, hwnd, AGENT_SEEN, |r| has_row(r, 0, CLAUDE, "working"));
    assert!(working.is_ok(), "never working: {working:?}");
    thread::sleep(Duration::from_millis(500));
    keep_capture(&app, hwnd, "task-5-working.bmp");
    // Still Working 3.5 s into the silence (the output calm would have said Done).
    thread::sleep(Duration::from_millis(3000));
    let still = rows(&app, hwnd).unwrap();
    assert!(has_row(&still, 0, CLAUDE, "working"), "{still:?}");
    let done = wait_rows(&app, hwnd, Duration::from_secs(6), |r| {
        has_row(r, 0, CLAUDE, "done")
    });
    assert!(done.is_ok(), "never done: {done:?}");
    // The text after the OSC does not bring Working back.
    thread::sleep(Duration::from_millis(1500));
    let after = rows(&app, hwnd).unwrap();
    assert!(has_row(&after, 0, CLAUDE, "done"), "{after:?}");
    keep_capture(&app, hwnd, "task-5-done.bmp");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn fake_claude_without_osc_uses_output_activity() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    install_fake_claude(&app);
    app.type_text(
        hwnd,
        &run_fake(&app, "banner wait:5000 text:3000 wait:20000"),
    );
    // Seen while silent: the agent's logo, nothing to say yet.
    let seen = wait_rows(&app, hwnd, AGENT_SEEN, |r| has_row(r, 0, CLAUDE, "idle"));
    assert!(seen.is_ok(), "never seen: {seen:?}");
    let working = wait_rows(&app, hwnd, Duration::from_secs(5), |r| {
        has_row(r, 0, CLAUDE, "working")
    });
    assert!(working.is_ok(), "never working: {working:?}");
    let started = std::time::Instant::now();
    // The text lasts 3 s, then 3 s of calm: Done, at least 3 s after Working was first seen
    // even if that sight came 1.5 s late.
    let done = wait_rows(&app, hwnd, Duration::from_secs(10), |r| {
        has_row(r, 0, CLAUDE, "done")
    });
    assert!(done.is_ok(), "never done: {done:?}");
    assert!(
        started.elapsed() >= Duration::from_secs(3),
        "done before the calm: {:?}",
        started.elapsed()
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn agent_exit_restores_the_terminal_logo() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    install_fake_claude(&app);
    app.type_text(hwnd, &run_fake(&app, "banner wait:3000 text:2000"));
    let working = wait_rows(&app, hwnd, AGENT_SEEN, |r| has_row(r, 0, CLAUDE, "working"));
    assert!(working.is_ok(), "never working: {working:?}");
    // The fake ends with the text; the shell's prompt asks for a snapshot, which finds none.
    let gone = wait_rows(&app, hwnd, Duration::from_secs(7), |r| {
        has_row(r, 0, "terminal", "idle")
    });
    assert!(gone.is_ok(), "the agent's logo stayed: {gone:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn activating_the_tab_clears_done() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    install_fake_claude(&app);
    // The agent of the first tab works while the second tab is active.
    app.type_text(
        hwnd,
        &run_fake(&app, "banner wait:5000 text:1500 wait:30000"),
    );
    let seen = wait_rows(&app, hwnd, AGENT_SEEN, |r| has_row(r, 0, CLAUDE, "idle"));
    assert!(seen.is_ok(), "never seen: {seen:?}");
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "DOLFTWO");
    let done = wait_rows(&app, hwnd, Duration::from_secs(12), |r| {
        has_row(r, 0, CLAUDE, "done")
    });
    assert!(done.is_ok(), "never done in the background: {done:?}");
    // Done stays while the tab is not looked at.
    thread::sleep(Duration::from_millis(500));
    assert!(has_row(&rows(&app, hwnd).unwrap(), 0, CLAUDE, "done"));
    app.tab_command(hwnd, PREV_TAB);
    let cleared = wait_rows(&app, hwnd, Duration::from_secs(3), |r| {
        has_row(r, 0, CLAUDE, "idle")
    });
    assert!(cleared.is_ok(), "Done was not cleared: {cleared:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn result_for_a_closed_tab_is_dropped() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    install_fake_claude(&app);
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "DOLFTWO");
    // Output in the second tab asks for snapshots; the tab closes while they are pending.
    app.type_text(hwnd, &run_fake(&app, "text:3000"));
    thread::sleep(Duration::from_millis(700));
    app.tab_command(hwnd, CLOSE_TAB);
    assert_eq!(
        app.wait_children("cmd.exe", 1, Duration::from_secs(8)),
        Ok(())
    );
    // Past the snapshot window: the result for the closed tab came and went.
    thread::sleep(Duration::from_secs(3));
    assert!(app.is_running(), "the app ended");
    let left = rows(&app, hwnd).unwrap();
    assert!(
        left.len() == 1 && has_row(&left, 0, "terminal", "idle"),
        "{left:?}"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

// Split panes (E12). The pane commands go through the debug-only `"DolfTerm.TestCommand"` hook
// like the tab commands: `Alt+Shift` chords cannot be posted (the modifiers are read with
// `GetKeyState`).
#[cfg(debug_assertions)]
mod panes {
    use std::thread;
    use std::time::Duration;

    use dolf_render::RectF;
    use dolf_uiprobe as ui_probe;

    use dolf_ui::chrome::sidebar::{HEADER_H, ROW_H};

    use super::common::{
        CLOSE_TAB, Dolfterm, FOCUS_DOWN, FOCUS_LEFT, FOCUS_RIGHT, FOCUS_UP, MK_LBUTTON, SPLIT_DOWN,
        SPLIT_RIGHT,
    };
    use super::{
        SHELL_START, changed_inside, keep_capture, open_new_session_view, pick_folder_in_view,
        rows, wait_shell_ready, wait_tab_ready,
    };

    /// One pane's row of the debug dump (test command 5).
    #[derive(Debug, Clone, Copy)]
    struct PaneRow {
        tab: usize,
        pane: u64,
        focused: bool,
        cols: u16,
        /// The pane's rectangle in client pixels: x, y, w, h.
        rect: (i32, i32, i32, i32),
        /// A separator drag is active in the window.
        drag: bool,
    }

    impl PaneRow {
        fn parse(line: &str) -> PaneRow {
            let field = |key: &str| {
                line.split_whitespace()
                    .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
                    .unwrap_or_else(|| panic!("no {key} in {line:?}"))
            };
            let r: Vec<i32> = field("rect")
                .split(',')
                .map(|v| v.parse().unwrap())
                .collect();
            PaneRow {
                tab: field("tab").parse().unwrap(),
                pane: field("pane").parse().unwrap(),
                focused: field("focused") == "1",
                cols: field("cols").parse().unwrap(),
                rect: (r[0], r[1], r[2], r[3]),
                drag: field("drag") == "1",
            }
        }

        fn center(&self) -> (i32, i32) {
            let (x, y, w, h) = self.rect;
            (x + w / 2, y + h / 2)
        }
    }

    /// The sidebar rows now, one per pane in reading order.
    fn pane_rows(app: &Dolfterm, hwnd: isize) -> Vec<PaneRow> {
        rows(app, hwnd)
            .expect("the rows were not written")
            .iter()
            .map(|l| PaneRow::parse(l))
            .collect()
    }

    /// Waits up to `timeout` for the pane rows to satisfy `pred`; returns the last ones.
    fn wait_pane_rows(
        app: &Dolfterm,
        hwnd: isize,
        timeout: Duration,
        pred: impl Fn(&[PaneRow]) -> bool,
    ) -> Result<Vec<PaneRow>, Vec<PaneRow>> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            let now = pane_rows(app, hwnd);
            if pred(&now) {
                return Ok(now);
            }
            if std::time::Instant::now() >= deadline {
                return Err(now);
            }
            thread::sleep(Duration::from_millis(100));
        }
    }

    /// A shell titled `izq`, split to the right: a second shell titled `der` in the new pane,
    /// which has the focus.
    fn two_panes(app: &Dolfterm, hwnd: isize) {
        wait_shell_ready(app, hwnd);
        wait_tab_ready(app, hwnd, "izq");
        app.tab_command(hwnd, SPLIT_RIGHT);
        assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
        wait_tab_ready(app, hwnd, "der");
    }

    #[test]
    fn split_right_starts_a_second_shell_side_by_side() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        two_panes(&app, hwnd);
        app.type_text(hwnd, "echo right pane\r");
        thread::sleep(Duration::from_millis(500));
        keep_capture(&app, hwnd, "task-5-panes.bmp");
        // Alt+Left: the left pane has the focus again, and the tab shows its title.
        app.tab_command(hwnd, FOCUS_LEFT);
        let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
        assert!(title.is_ok(), "title stayed {title:?}");
        // Typing goes to the focused pane.
        wait_tab_ready(&app, hwnd, "izq2");
        app.tab_command(hwnd, FOCUS_RIGHT);
        let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "der");
        assert!(title.is_ok(), "title stayed {title:?}");
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }

    #[test]
    fn closing_a_pane_keeps_the_tab_and_focuses_the_sibling() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        two_panes(&app, hwnd);
        // Ctrl+Shift+W closes the focused pane only.
        app.tab_command(hwnd, CLOSE_TAB);
        assert_eq!(
            app.wait_children("cmd.exe", 1, Duration::from_secs(8)),
            Ok(())
        );
        let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
        assert!(title.is_ok(), "title stayed {title:?}");
        assert!(app.is_running(), "closing a pane closed the window");
        // The pane left takes the keys, and closing it now closes the window.
        wait_tab_ready(&app, hwnd, "solo");
        app.tab_command(hwnd, CLOSE_TAB);
        let status = app
            .wait_exit(Duration::from_secs(8))
            .expect("closing the last pane did not close the window");
        assert_eq!(status.code(), Some(0));
    }

    #[test]
    fn exit_in_one_pane_collapses_it() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        two_panes(&app, hwnd);
        app.type_text(hwnd, "exit\r");
        assert_eq!(
            app.wait_children("cmd.exe", 1, Duration::from_secs(8)),
            Ok(())
        );
        let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
        assert!(title.is_ok(), "title stayed {title:?}");
        assert!(app.is_running(), "a pane's exit closed the window");
        app.type_text(hwnd, "exit\r");
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }

    #[test]
    fn unfocused_visible_pane_renders_its_output() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        two_panes(&app, hwnd);
        // About five seconds of silence, then output, while the left pane has the focus.
        app.type_text(hwnd, "ping -n 6 127.0.0.1 > nul & echo FIN\r");
        app.tab_command(hwnd, FOCUS_LEFT);
        let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
        assert!(title.is_ok(), "title stayed {title:?}");
        let before = app
            .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(2))
            .expect("the window did not settle");
        let pane = app.chrome(hwnd, 1, true).pane;
        let right = RectF {
            x: pane.x + pane.w / 2.0 + 2.0,
            w: pane.w / 2.0 - 2.0,
            ..pane
        };
        thread::sleep(Duration::from_secs(7));
        let after = ui_probe::capture_client(hwnd, app.pid).unwrap();
        assert!(
            changed_inside(hwnd, &before, &after, right),
            "the right pane's output was not drawn while it had no focus"
        );
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }

    #[test]
    fn eight_panes_is_the_limit() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        wait_shell_ready(&app, hwnd);
        // Four quadrants, then each split again to the right: 2 rows of 4 panes.
        for cmd in [
            SPLIT_RIGHT, // A | B, focus B
            SPLIT_DOWN,  // B over C, focus C
            FOCUS_LEFT,  // A
            SPLIT_DOWN,  // A over D, focus D
            SPLIT_RIGHT, // D | E, focus E
            FOCUS_UP,    // A
            SPLIT_RIGHT, // A | F, focus F
            FOCUS_RIGHT, // B
            SPLIT_RIGHT, // B | G, focus G
            FOCUS_DOWN,  // C
            SPLIT_RIGHT, // C | H, focus H
        ] {
            app.tab_command(hwnd, cmd);
        }
        assert_eq!(
            app.wait_children("cmd.exe", 8, Duration::from_secs(20)),
            Ok(())
        );
        // A ninth pane is refused by the cap alone: H (a quarter of the width, half the
        // height) still has room for a split down, which the minimum would allow.
        app.tab_command(hwnd, SPLIT_DOWN);
        thread::sleep(Duration::from_secs(2));
        assert_eq!(app.count_children("cmd.exe"), 8);
        assert!(app.is_running());
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(10)).is_some());
    }

    #[test]
    fn click_focuses_the_pane_under_the_pointer() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        two_panes(&app, hwnd);
        let panes = pane_rows(&app, hwnd);
        assert_eq!(panes.len(), 2, "{panes:?}");
        let left = panes[0];
        assert!(!left.focused && panes[1].focused, "{panes:?}");
        // A click (with the focus a real activation gives) in the middle of the left pane.
        app.chrome_click(hwnd, left.center());
        let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
        assert!(title.is_ok(), "title stayed {title:?}");
        // The keys go to the pane clicked.
        wait_tab_ready(&app, hwnd, "izq2");
        let panes = pane_rows(&app, hwnd);
        assert!(panes[0].focused && !panes[1].focused, "{panes:?}");
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }

    #[test]
    fn an_unfocused_window_click_does_not_move_the_pane_focus() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        two_panes(&app, hwnd);
        let left = pane_rows(&app, hwnd)[0];
        // As if the window were in the background (S20): a posted click focuses nothing.
        ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
        app.left_click(hwnd, left.center());
        thread::sleep(Duration::from_millis(1000));
        let panes = pane_rows(&app, hwnd);
        assert!(!panes[0].focused && panes[1].focused, "{panes:?}");
        wait_tab_ready(&app, hwnd, "der2");
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }

    #[test]
    fn dragging_the_separator_resizes_both_panes() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        two_panes(&app, hwnd);
        let before = pane_rows(&app, hwnd);
        let (left, right) = (before[0], before[1]);
        // The separator's line starts right after the left pane.
        let (x, y) = (left.rect.0 + left.rect.2, left.center().1);
        ui_probe::post_focus(hwnd, app.pid).unwrap();
        app.left_down(hwnd, (x, y));
        app.mouse_move(hwnd, (x + 100, y), MK_LBUTTON);
        app.mouse_move(hwnd, (x + 200, y), MK_LBUTTON);
        app.left_up(hwnd, (x + 200, y));
        let after = wait_pane_rows(&app, hwnd, Duration::from_secs(5), |p| {
            p.len() == 2 && p[0].cols > left.cols && p[1].cols < right.cols
        });
        assert!(after.is_ok(), "before {before:?}, after {after:?}");
        let after = after.unwrap();
        assert_eq!(
            after[0].rect.2 + after[1].rect.2,
            left.rect.2 + right.rect.2
        );
        // A press on the separator moves no focus.
        assert!(after[1].focused, "{after:?}");
        // The drag ended with the release: a later move resizes nothing.
        app.mouse_move(hwnd, (x - 100, y), 0);
        thread::sleep(Duration::from_millis(500));
        let later = pane_rows(&app, hwnd);
        assert_eq!(later[0].cols, after[0].cols, "{later:?}");
        // Dragged far past the window's edge, the right pane keeps its 20 columns (E12).
        let x = after[0].rect.0 + after[0].rect.2;
        app.left_down(hwnd, (x, y));
        app.mouse_move(hwnd, (x + 3000, y), MK_LBUTTON);
        app.left_up(hwnd, (x + 3000, y));
        let edge = wait_pane_rows(&app, hwnd, Duration::from_secs(5), |p| p[1].cols == 20);
        assert!(edge.is_ok(), "{edge:?}");
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }

    #[test]
    fn a_separator_drag_ends_on_cancel_focus_loss_or_its_pane_closing() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        two_panes(&app, hwnd);
        let left = pane_rows(&app, hwnd)[0];
        assert!(!left.drag, "{left:?}");
        let at = (left.rect.0 + left.rect.2, left.center().1);
        let dragging = |app: &Dolfterm| {
            let rows = pane_rows(app, hwnd);
            assert!(rows.iter().all(|r| r.drag == rows[0].drag), "{rows:?}");
            rows[0].drag
        };
        // The capture is lost mid-drag (MouseCancel): the drag and its cursor end.
        ui_probe::post_focus(hwnd, app.pid).unwrap();
        app.left_down(hwnd, at);
        assert!(dragging(&app), "the press on the separator started no drag");
        ui_probe::post_capture_lost(hwnd, app.pid).unwrap();
        assert!(!dragging(&app), "a lost capture kept the drag");
        app.left_up(hwnd, at);
        // The window loses the focus mid-drag.
        ui_probe::post_focus(hwnd, app.pid).unwrap();
        app.left_down(hwnd, at);
        assert!(dragging(&app));
        ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
        assert!(!dragging(&app), "a focus loss kept the drag");
        app.left_up(hwnd, at);
        // A pane of the dragged separator closes mid-drag: the separator is gone.
        ui_probe::post_focus(hwnd, app.pid).unwrap();
        app.left_down(hwnd, at);
        assert!(dragging(&app));
        app.tab_command(hwnd, CLOSE_TAB);
        let one = wait_pane_rows(&app, hwnd, Duration::from_secs(8), |p| p.len() == 1);
        let one = one.expect("the pane did not close");
        assert!(
            !one[0].drag,
            "the drag went on without its separator: {one:?}"
        );
        app.left_up(hwnd, at);
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }

    #[test]
    fn a_press_keeps_selecting_in_its_own_pane_over_another() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        two_panes(&app, hwnd);
        app.type_text(hwnd, "cls&echo DOLFRIGHT\r");
        app.tab_command(hwnd, FOCUS_LEFT);
        let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
        assert!(title.is_ok(), "title stayed {title:?}");
        app.type_text(hwnd, "cls&echo DOLFLEFT\r");
        app.tab_command(hwnd, FOCUS_RIGHT);
        let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "der");
        assert!(title.is_ok(), "title stayed {title:?}");
        let right = pane_rows(&app, hwnd)[1];
        // From the left pane's first cell to row 0 near the right pane's far edge: the press
        // focuses the left pane, which keeps the button and clamps the selection to its own
        // row 0 (copied on release).
        let start = Dolfterm::first_cell(hwnd);
        let end = (right.rect.0 + right.rect.2 - 4, start.1);
        let clip = app.host_dir().join("clipboard.txt");
        // Until both shells have cleared their screens, row 0 holds something else: try again.
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let copied = loop {
            ui_probe::post_focus(hwnd, app.pid).unwrap();
            app.left_down(hwnd, start);
            app.mouse_move(hwnd, (start.0 + 40, start.1), MK_LBUTTON);
            app.mouse_move(hwnd, end, MK_LBUTTON);
            app.left_up(hwnd, end);
            thread::sleep(Duration::from_millis(250));
            let text = std::fs::read_to_string(&clip).ok();
            if text.as_deref() == Some("DOLFLEFT") || std::time::Instant::now() >= deadline {
                break text;
            }
        };
        assert_eq!(copied.as_deref(), Some("DOLFLEFT"));
        let panes = pane_rows(&app, hwnd);
        assert!(panes[0].focused && !panes[1].focused, "{panes:?}");
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }

    #[test]
    fn sidebar_has_one_row_per_pane_and_click_focuses_it() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        two_panes(&app, hwnd);
        let panes = pane_rows(&app, hwnd);
        assert_eq!(panes.len(), 2, "{panes:?}");
        assert!(panes.iter().all(|p| p.tab == 0), "{panes:?}");
        assert_ne!(panes[0].pane, panes[1].pane);
        // Both panes started in the same folder: one group header, then the two rows.
        let list = app
            .chrome(hwnd, 1, true)
            .sidebar_parts
            .expect("the sidebar starts open")
            .list;
        let first = RectF {
            y: list.y + HEADER_H,
            h: ROW_H,
            ..list
        };
        app.chrome_click(hwnd, Dolfterm::center_px(hwnd, first));
        let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
        assert!(title.is_ok(), "title stayed {title:?}");
        let panes = pane_rows(&app, hwnd);
        assert!(panes[0].focused && !panes[1].focused, "{panes:?}");
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }

    #[test]
    fn wheel_over_an_unfocused_pane_scrolls_it() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        wait_shell_ready(&app, hwnd);
        // History in the left pane, then the split: the right pane has the focus.
        app.type_text(hwnd, "for /l %i in (1,1,200) do @echo %i\r");
        wait_tab_ready(&app, hwnd, "izq");
        app.tab_command(hwnd, SPLIT_RIGHT);
        assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
        wait_tab_ready(&app, hwnd, "der");
        let left = pane_rows(&app, hwnd)[0];
        let live = app
            .wait_stable_capture(hwnd, Duration::from_millis(500), Duration::from_secs(10))
            .expect("the window did not settle");
        app.wheel_at(hwnd, left.center(), 120);
        let scrolled = app
            .wait_capture_other_than(hwnd, &live, Duration::from_secs(3))
            .expect("the wheel did not scroll the left pane");
        let scale = super::common::scale(hwnd);
        #[allow(clippy::cast_precision_loss)]
        let (x, w) = (left.rect.0 as f32 / scale, left.rect.2 as f32 / scale);
        let pane = app.chrome(hwnd, 1, true).pane;
        let left_dip = RectF { x, w, ..pane };
        assert!(
            changed_inside(hwnd, &live, &scrolled, left_dip),
            "the left pane did not scroll"
        );
        // The focus stayed on the right pane.
        let panes = pane_rows(&app, hwnd);
        assert!(!panes[0].focused && panes[1].focused, "{panes:?}");
        let title = Dolfterm::wait_title(hwnd, Duration::from_secs(1), |t| t == "der");
        assert!(title.is_ok(), "title is {title:?}");
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }

    #[test]
    fn a_split_down_stacks_two_panes_beside_the_first() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        two_panes(&app, hwnd);
        app.tab_command(hwnd, SPLIT_DOWN);
        assert_eq!(app.wait_children("cmd.exe", 3, SHELL_START), Ok(()));
        wait_tab_ready(&app, hwnd, "abajo");
        app.type_text(hwnd, "echo bottom pane\r");
        let panes = wait_pane_rows(&app, hwnd, Duration::from_secs(5), |p| p.len() == 3);
        let panes = panes.expect("three rows");
        let (left, top, bottom) = (panes[0], panes[1], panes[2]);
        // The left pane keeps the whole height; the right half is split top and bottom, with a
        // 1 px line between them, and the new bottom pane has the focus.
        assert_eq!(top.rect.0, bottom.rect.0, "{panes:?}");
        assert_eq!(top.rect.1 + top.rect.3 + 1, bottom.rect.1, "{panes:?}");
        assert_eq!(left.rect.3, top.rect.3 + 1 + bottom.rect.3, "{panes:?}");
        assert!(bottom.focused && !top.focused && !left.focused, "{panes:?}");
        thread::sleep(Duration::from_millis(500));
        keep_capture(&app, hwnd, "task-6-panes.bmp");
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }

    #[test]
    fn a_split_starts_in_the_focused_panes_folder() {
        let mut app = Dolfterm::launch_with_test_host(None);
        let hwnd = app.window();
        wait_shell_ready(&app, hwnd);
        // A second tab in another folder than the configured one (the fallback).
        let picked = tempfile::tempdir().unwrap();
        std::fs::write(picked.path().join("marker.txt"), "x").unwrap();
        open_new_session_view(&app, hwnd);
        pick_folder_in_view(&app, hwnd, picked.path());
        app.chrome_click(hwnd, app.new_session_points(hwnd, 2).open_terminal);
        assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
        wait_tab_ready(&app, hwnd, "dos");
        app.tab_command(hwnd, SPLIT_RIGHT);
        assert_eq!(app.wait_children("cmd.exe", 3, SHELL_START), Ok(()));
        // The new pane (focused) runs in the picked folder.
        app.type_text(hwnd, "if exist marker.txt title OK\r");
        let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "OK");
        assert!(
            title.is_ok(),
            "the new pane is not in the folder: {title:?}"
        );
        ui_probe::post_close(hwnd, app.pid).unwrap();
        assert!(app.wait_exit(Duration::from_secs(8)).is_some());
    }
}
