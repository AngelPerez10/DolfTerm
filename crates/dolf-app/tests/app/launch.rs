//! Starting and ending: the manifest, the shell, the logs, the metrics and the mitigations.

use std::thread;
use std::time::Duration;

use dolf_uiprobe::{self as ui_probe, PlatformError};

use super::common;
use super::common::{CLOSE_TAB, Dolfterm, SC_MINIMIZE, SC_RESTORE};
use super::support::{SHELL_START, wait_file, wait_line};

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
