//! The project in the header of a pane, with a repository in the folder of the shell.
#![cfg(debug_assertions)]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use dolf_uiprobe as ui_probe;

use super::common::{Dolfterm, SC_MINIMIZE, SC_RESTORE, header};
use super::support::{changed_inside, keep_capture, wait_host_file, wait_shell_ready};

/// Test command: write what is known of the project.
const DUMP_PROJECT: u32 = 15;
/// How long a change may take to be read: the calm, and a rest after a slow reading.
const READ: Duration = Duration::from_secs(10);

/// Runs the real git in `folder`, away from the settings of whoever runs the tests.
fn git(app: &Dolfterm, folder: &Path, args: &[&str]) {
    let mut git = Command::new("git");
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            git.env_remove(name);
        }
    }
    let done = git
        .current_dir(folder)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", app.host_dir().join("no.gitconfig"))
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}: {done:?}");
}

/// A repository in `folder`, on `main`, with a Rust package and one commit.
fn repository(app: &Dolfterm, folder: &Path) {
    fs::create_dir_all(folder.join("src")).unwrap();
    fs::write(folder.join("Cargo.toml"), "[package]\nname = \"demo\"\n").unwrap();
    fs::write(folder.join("src/lib.rs"), "one\ntwo\nthree\n").unwrap();
    git(app, folder, &["init", "-q", "-b", "main"]);
    git(app, folder, &["config", "user.name", "Test"]);
    git(
        app,
        folder,
        &["config", "user.email", "test@example.invalid"],
    );
    git(app, folder, &["config", "core.autocrlf", "false"]);
    git(app, folder, &["add", "."]);
    git(app, folder, &["commit", "-q", "-m", "one"]);
}

/// Waits until the header knows `wanted`.
#[track_caller]
fn wait_project(app: &Dolfterm, hwnd: isize, wanted: &str) {
    let asked = || app.tab_command(hwnd, DUMP_PROJECT);
    asked();
    let seen = wait_host_file(app, "project.txt", READ, |text| {
        let found = text.is_some_and(|text| text.contains(wanted));
        if !found {
            asked();
        }
        found
    });
    assert!(seen.is_ok(), "never {wanted:?}: {seen:?}");
}

const CLEAN: &str = "language=Some(Rust) branch=true changes=Some(Changes { files: 0,";
const NONE: &str = "language=None branch=false changes=None";

#[test]
fn the_header_follows_the_shell_and_what_its_commands_change() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let repo = app.work_dir().join("demo");
    repository(&app, &repo);
    wait_project(&app, hwnd, NONE);
    let bar = header(&app.chrome(hwnd, 1, true));
    let calm = Duration::from_millis(400);
    let shot = |what: &str| {
        app.wait_stable_capture(hwnd, calm, Duration::from_secs(5))
            .unwrap_or_else(|| panic!("{what}: the window did not settle"))
    };
    let outside = shot("outside");

    app.type_text(hwnd, "cd demo\r");
    wait_project(&app, hwnd, CLEAN);
    let clean = shot("clean");
    assert!(changed_inside(hwnd, &outside, &clean, bar));

    // A command of the shell changes a file.
    app.type_text(hwnd, "echo four>>src\\lib.rs\r");
    let changed = "files: 1, lines: Some(Lines { added: 1, removed: 0 })";
    wait_project(&app, hwnd, changed);
    // Like `git diff HEAD`: a new file counts once it is added. The shells of the tests do not
    // find git.
    fs::write(repo.join("new.txt"), "new\n").unwrap();
    git(&app, &repo, &["add", "new.txt"]);
    app.type_text(hwnd, "cd .\r");
    let added = "files: 2, lines: Some(Lines { added: 2, removed: 0 })";
    wait_project(&app, hwnd, added);
    let two = shot("two files");
    assert!(changed_inside(hwnd, &clean, &two, bar));
    keep_capture(&app, hwnd, "pane-header.bmp");

    // Out of the repository, nothing of it is left.
    app.type_text(hwnd, "cd ..\r");
    wait_project(&app, hwnd, NONE);
    app.close(hwnd);
}

/// Waits, without touching the app, until it read a project after the first `before`.
#[track_caller]
fn wait_reading(app: &Dolfterm, before: usize) {
    let limit = Instant::now() + READ;
    while app.project_readings() <= before {
        assert!(Instant::now() < limit, "nothing was read");
        thread::sleep(Duration::from_millis(50));
    }
}

/// Waits until nothing is left to read: the prompts of the shell were seen and read.
fn wait_idle(app: &Dolfterm) -> usize {
    let mut seen = app.project_readings();
    loop {
        thread::sleep(Duration::from_millis(1500));
        let now = app.project_readings();
        if now == seen {
            return now;
        }
        seen = now;
    }
}

#[test]
fn coming_back_to_the_window_reads_again() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let repo = app.work_dir().join("demo");
    repository(&app, &repo);
    app.type_text(hwnd, "cd demo\r");
    wait_project(&app, hwnd, CLEAN);
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    let before = wait_idle(&app);
    let bar = header(&app.chrome(hwnd, 1, true));
    let calm = Duration::from_millis(400);
    let clean = app.wait_stable_capture(hwnd, calm, READ).unwrap();
    // An editor writes a file: nobody told the terminal.
    fs::write(repo.join("src/lib.rs"), "one\nthree\n").unwrap();
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    // It wakes by itself after the calm, and then draws what it read.
    wait_reading(&app, before);
    let limit = Instant::now() + READ;
    let shot = || ui_probe::capture_client(hwnd, app.pid).unwrap();
    while !changed_inside(hwnd, &clean, &shot(), bar) {
        assert!(Instant::now() < limit, "the header was not drawn again");
        thread::sleep(Duration::from_millis(50));
    }
    let changed = "files: 1, lines: Some(Lines { added: 0, removed: 1 })";
    wait_project(&app, hwnd, changed);
    app.close(hwnd);
}

#[test]
fn a_minimised_window_reads_when_it_is_seen_again() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let before = wait_idle(&app);
    ui_probe::post_syscommand(hwnd, app.pid, SC_MINIMIZE).unwrap();
    app.type_text(hwnd, "cd .\r");
    // Ten times the calm.
    thread::sleep(Duration::from_secs(3));
    assert_eq!(app.project_readings(), before);
    ui_probe::post_syscommand(hwnd, app.pid, SC_RESTORE).unwrap();
    wait_reading(&app, before);
    app.close(hwnd);
}
