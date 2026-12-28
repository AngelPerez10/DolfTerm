//! The project bar over the terminal, with a repository in the folder of the shell.
#![cfg(debug_assertions)]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use dolf_uiprobe as ui_probe;

use super::common::Dolfterm;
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

/// Waits until the bar knows `wanted`.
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
fn the_bar_follows_the_shell_and_what_its_commands_change() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let repo = app.work_dir().join("demo");
    repository(&app, &repo);
    wait_project(&app, hwnd, NONE);
    let bar = app.chrome(hwnd, 1, true).project_bar;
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
    keep_capture(&app, hwnd, "project-bar.bmp");

    // Out of the repository, nothing of it is left.
    app.type_text(hwnd, "cd ..\r");
    wait_project(&app, hwnd, NONE);
    app.close(hwnd);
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
    // An editor writes a file: nobody told the terminal.
    fs::write(repo.join("src/lib.rs"), "one\nthree\n").unwrap();
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    let changed = "files: 1, lines: Some(Lines { added: 0, removed: 1 })";
    wait_project(&app, hwnd, changed);
    app.close(hwnd);
}
