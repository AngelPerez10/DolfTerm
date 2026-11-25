//! End-to-end tests of `dolfterm.exe`: each launches the real binary with a temporary
//! `--config` (Command Prompt) and drives it only through `ui_probe` posts to its own window.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::thread;
use std::time::Duration;

use common::{Dolfterm, SC_MINIMIZE, SC_RESTORE};
use dolf_platform::{PlatformError, ui_probe};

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
