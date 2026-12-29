//! The state of the agents in the sidebar, with a stand-in `claude.exe`.

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use dolf_uiprobe as ui_probe;

use super::common;
use super::common::{CLOSE_TAB, Dolfterm, PREV_TAB};
use super::support::{
    SHELL_START, has_row, keep_capture, rows, wait_rows, wait_shell_ready, wait_tab_ready,
};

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

/// The logo of Claude in the rows: its index in `AGENTS`.
#[cfg(debug_assertions)]
const CLAUDE: &str = "0";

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
    let before = app.project_readings();
    let done = wait_rows(&app, hwnd, Duration::from_secs(6), |r| {
        has_row(r, 0, CLAUDE, "done")
    });
    assert!(done.is_ok(), "never done: {done:?}");
    // The text after the OSC does not bring Working back. The end of the turn reads the project
    // again: the agent may have changed it.
    thread::sleep(Duration::from_millis(1500));
    let after = rows(&app, hwnd).unwrap();
    assert!(has_row(&after, 0, CLAUDE, "done"), "{after:?}");
    assert!(app.project_readings() > before);
    keep_capture(&app, hwnd, "task-5-done.bmp");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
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
    app.type_text(hwnd, "rem task\r");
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
    assert!(app.wait_exit().is_some());
}

#[cfg(debug_assertions)]
#[test]
fn agent_exit_restores_the_terminal_logo() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    install_fake_claude(&app);
    app.type_text(hwnd, &run_fake(&app, "banner wait:4000 text:2000"));
    let seen = wait_rows(&app, hwnd, AGENT_SEEN, |r| has_row(r, 0, CLAUDE, "idle"));
    assert!(seen.is_ok(), "never seen: {seen:?}");
    app.type_text(hwnd, "rem task\r");
    let working = wait_rows(&app, hwnd, AGENT_SEEN, |r| has_row(r, 0, CLAUDE, "working"));
    assert!(working.is_ok(), "never working: {working:?}");
    // The fake ends with the text; the shell's prompt asks for a snapshot, which finds none.
    let gone = wait_rows(&app, hwnd, Duration::from_secs(7), |r| {
        has_row(r, 0, "terminal", "idle")
    });
    assert!(gone.is_ok(), "the agent's logo stayed: {gone:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

#[cfg(debug_assertions)]
#[test]
fn activating_the_tab_clears_done() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    install_fake_claude(&app);
    // The agent of the first tab works while the second tab is active. It writes several times:
    // on a busy computer the first one may come before its task.
    let bursts = "wait:5000 text:1500 ".repeat(4);
    app.type_text(hwnd, &run_fake(&app, &format!("banner {bursts}wait:30000")));
    let seen = wait_rows(&app, hwnd, AGENT_SEEN, |r| has_row(r, 0, CLAUDE, "idle"));
    assert!(seen.is_ok(), "never seen: {seen:?}");
    app.type_text(hwnd, "rem task\r");
    app.open_terminal_tab(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "DOLFTWO");
    let done = wait_rows(&app, hwnd, Duration::from_secs(30), |r| {
        has_row(r, 0, CLAUDE, "done")
    });
    assert!(done.is_ok(), "never done in the background: {done:?}");
    // Done stays while the tab is not looked at.
    thread::sleep(Duration::from_millis(500));
    assert!(has_row(&rows(&app, hwnd).unwrap(), 0, CLAUDE, "done"));
    app.tab_command(hwnd, PREV_TAB);
    let cleared = wait_rows(&app, hwnd, Duration::from_secs(3), |r| {
        has_row(r, 0, CLAUDE, "waiting")
    });
    assert!(cleared.is_ok(), "Done was not cleared: {cleared:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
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
    assert!(app.wait_exit().is_some());
}

#[cfg(debug_assertions)]
#[test]
fn an_idle_agent_that_prints_delayed_startup_messages_stays_idle() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    install_fake_claude(&app);
    app.type_text(
        hwnd,
        &run_fake(&app, "banner wait:4000 text:2000 wait:15000"),
    );
    let seen = wait_rows(&app, hwnd, AGENT_SEEN, |r| has_row(r, 0, CLAUDE, "idle"));
    assert!(seen.is_ok(), "never seen: {seen:?}");
    // Covers the delayed output and a full calm interval after it.
    for _ in 0..20 {
        thread::sleep(Duration::from_millis(500));
        let current = rows(&app, hwnd).unwrap();
        assert!(has_row(&current, 0, CLAUDE, "idle"), "{current:?}");
    }
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}
