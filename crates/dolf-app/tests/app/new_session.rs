//! The New session view.

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use dolf_uiprobe as ui_probe;

use super::common;
use super::common::{Dolfterm, NEW_TAB, PREV_TAB};
use super::input::select_until;
use super::support::{
    SHELL_START, open_new_session_view, pick_folder_in_view, wait_host_file, wait_line,
    wait_shell_ready, wait_tab_ready,
};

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
    assert!(app.wait_exit().is_some());
}

/// The folder button of the sidebar: nothing if the picker is cancelled, else New session there.
#[cfg(debug_assertions)]
#[test]
fn the_folder_button_opens_new_session_in_the_picked_folder() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let picks = |n: usize| {
        let done = wait_host_file(&app, "dialogs.log", Duration::from_secs(5), |t| {
            t.is_some_and(|t| t.lines().filter(|l| *l == "pick").count() == n)
        });
        assert!(done.is_ok(), "the folder picker did not run: {done:?}");
    };
    let parts = app.chrome(hwnd, 1, true).sidebar_parts.expect("sidebar");
    let button = Dolfterm::center_px(hwnd, parts.folder);
    app.chrome_click(hwnd, button);
    picks(1);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(1), |t| t == "New session");
    assert!(title.is_err(), "cancelled, and a view opened");
    let picked = tempfile::tempdir().unwrap();
    std::fs::write(picked.path().join("marker.txt"), "x").unwrap();
    app.set_picked_folder(picked.path());
    app.chrome_click(hwnd, button);
    picks(2);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "New session");
    assert!(title.is_ok(), "{title:?}");
    app.chrome_click(hwnd, app.new_session_points(hwnd, 2).open_terminal);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    app.type_text(hwnd, "if exist marker.txt title OK\r");
    let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "OK");
    assert!(title.is_ok(), "not in the picked folder: {title:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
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
    assert!(app.wait_exit().is_some());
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
    assert!(app.wait_exit().is_some());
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
    assert!(app.wait_exit().is_some());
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
    assert!(app.wait_exit().is_some());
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
    assert!(app.wait_exit().is_some());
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
    assert!(app.wait_exit().is_some());
}
