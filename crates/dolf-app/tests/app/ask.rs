//! Starting an agent from New session (S28), with a stand-in: the real ones are not on the
//! app's `PATH`.
#![cfg(debug_assertions)]

use std::thread;
use std::time::{Duration, Instant};

use dolf_uiprobe::{self as ui_probe, KeyStep};

use super::common::{Dolfterm, VK_RETURN};
use super::support::{
    SHELL_START, has_row, open_new_session_view, pick_folder_in_view, wait_rows, wait_shell_ready,
    wait_tab_ready,
};

/// Ends the agent on the screen with Enter, and the shell takes its place. An Enter right after it
/// showed something is not for it, so there may be more than one.
fn end_agent(app: &Dolfterm, hwnd: isize) {
    let deadline = Instant::now() + SHELL_START;
    loop {
        app.press_enter(hwnd);
        if app
            .wait_children("cmd.exe", 2, Duration::from_secs(1))
            .is_ok()
        {
            return;
        }
        assert!(Instant::now() < deadline, "the agent did not end");
    }
}

/// New session in front of an app that finds the agents `names`.
fn new_session_with(names: &[&str]) -> (Dolfterm, isize) {
    let app = Dolfterm::launch_with_agents(names);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    open_new_session_view(&app, hwnd);
    (app, hwnd)
}

#[test]
fn enter_with_a_prompt_starts_the_agent_and_then_a_shell() {
    let (app, hwnd) = new_session_with(&["claude"]);
    // What a shell would run or replace reaches the agent as it was written.
    let prompt = r#"say "50%" of %PATH% & title hacked > x.txt ^ $HOME \"#;
    app.type_text(hwnd, prompt);
    app.press_enter(hwnd);
    let asked = app.wait_asked(SHELL_START).expect("the agent did not run");
    let folder = app.work_dir().display().to_string();
    let args = ["--permission-mode", "manual", prompt].map(|arg| format!("{arg:?}"));
    assert_eq!(asked[0], folder);
    assert_eq!(asked[1..], args);
    // The tab is the agent's, and there is no shell in it yet.
    let rows = wait_rows(&app, hwnd, Duration::from_secs(8), |rows| {
        has_row(rows, 1, "0", "idle")
    });
    assert!(rows.is_ok(), "the agent is not in the sidebar: {rows:?}");
    assert_eq!(app.count_children("cmd.exe"), 1);
    // It ends, and the shell takes its place.
    end_agent(&app, hwnd);
    wait_tab_ready(&app, hwnd, "after");
    assert!(!app.work_dir().join("x.txt").exists());
    app.close(hwnd);
}

#[test]
fn the_send_button_opens_the_agent_with_nothing_to_do() {
    let (app, hwnd) = new_session_with(&["claude"]);
    app.chrome_click(hwnd, app.new_session_points(hwnd, 2).send);
    let asked = app.wait_asked(SHELL_START).expect("the agent did not run");
    assert_eq!(asked[1..], [r#""--permission-mode""#, r#""manual""#]);
    app.close(hwnd);
}

#[test]
fn a_prompt_nobody_can_take_stays_in_the_view() {
    // Its command line is not a checked one, so it is not started from here.
    let (app, hwnd) = new_session_with(&["gemini"]);
    app.type_text(hwnd, "fix the login");
    app.press_enter(hwnd);
    app.chrome_click(hwnd, app.new_session_points(hwnd, 2).send);
    assert_eq!(app.wait_asked(Duration::from_millis(1500)), None);
    assert_eq!(app.count_children("cmd.exe"), 1, "a terminal was opened");
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(1), |t| t == "New session");
    assert!(title.is_ok(), "{title:?}");
    app.close(hwnd);
}

#[test]
fn enter_without_a_prompt_opens_a_terminal_and_no_agent() {
    let (app, hwnd) = new_session_with(&["claude"]);
    app.type_text(hwnd, "  ");
    app.press_enter(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "plain");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(app.wait_asked(Duration::ZERO), None);
    app.close(hwnd);
}

/// The user asked for a change in one folder: the agent never makes it in another.
#[test]
fn an_agent_never_starts_in_another_folder() {
    let (app, hwnd) = new_session_with(&["claude"]);
    let parent = tempfile::tempdir().unwrap();
    let gone = parent.path().join("gone");
    std::fs::create_dir(&gone).unwrap();
    pick_folder_in_view(&app, hwnd, &gone);
    app.type_text(hwnd, "delete the tests");
    std::fs::remove_dir(&gone).unwrap();
    app.press_enter(hwnd);
    assert_eq!(app.wait_asked(Duration::from_millis(1500)), None);
    assert_eq!(app.count_children("cmd.exe"), 1, "a terminal was opened");
    // The view is back with the prompt, and the folder too.
    std::fs::create_dir(&gone).unwrap();
    app.press_enter(hwnd);
    let asked = app.wait_asked(SHELL_START).expect("the agent did not run");
    assert_eq!(asked[0], gone.display().to_string());
    assert_eq!(asked[3], r#""delete the tests""#);
    // Nobody has the folder any more before it is removed.
    end_agent(&app, hwnd);
    app.close(hwnd);
}

#[test]
fn an_agent_that_is_gone_gives_the_prompt_back() {
    let (app, hwnd) = new_session_with(&["claude"]);
    let agent = app.agent("claude");
    let away = agent.with_extension("away");
    std::fs::rename(&agent, &away).unwrap();
    app.type_text(hwnd, "fix the login");
    app.press_enter(hwnd);
    // What is typed for the agent is for nobody else.
    app.type_text(hwnd, "\r");
    assert_eq!(app.wait_asked(Duration::from_millis(1500)), None);
    assert_eq!(app.count_children("cmd.exe"), 1, "a terminal was opened");
    std::fs::rename(&away, &agent).unwrap();
    app.press_enter(hwnd);
    let asked = app.wait_asked(SHELL_START).expect("the agent did not run");
    assert_eq!(asked[3], r#""fix the login""#);
    app.close(hwnd);
}

/// Posts `step` of the Enter key and waits as long as a finger takes to the next.
fn enter(app: &Dolfterm, hwnd: isize, step: KeyStep) {
    ui_probe::post_key_event(hwnd, app.pid, VK_RETURN, step).unwrap();
    thread::sleep(Duration::from_millis(60));
}

/// Launches the agent with Enter, and presses it again at once: held down if `held`.
fn launch_with_a_double_press(app: &Dolfterm, hwnd: isize, held: bool) {
    app.type_text(hwnd, "fix the login");
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    enter(app, hwnd, KeyStep::Down);
    enter(app, hwnd, KeyStep::Up);
    enter(app, hwnd, KeyStep::Down);
    if held {
        // Long after the agent showed something.
        assert!(app.wait_asked(SHELL_START).is_some());
        for _ in 0..25 {
            enter(app, hwnd, KeyStep::Repeat);
        }
    }
    enter(app, hwnd, KeyStep::Up);
    assert!(app.wait_asked(SHELL_START).is_some());
}

/// The agent goes on (the stand-in ends with an Enter) until the user presses it again.
fn assert_the_next_enter_is_the_first(app: &Dolfterm, hwnd: isize) {
    thread::sleep(Duration::from_secs(1));
    assert_eq!(app.count_children("cmd.exe"), 1, "an Enter reached it");
    app.press_enter(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
}

/// The first thing that an agent asks is not answered by a double press.
#[test]
fn a_double_press_of_enter_is_not_for_the_agent() {
    for held in [false, true] {
        let (app, hwnd) = new_session_with(&["claude"]);
        launch_with_a_double_press(&app, hwnd, held);
        assert_the_next_enter_is_the_first(&app, hwnd);
        app.close(hwnd);
    }
}

/// Nor by whoever gets impatient while it shows nothing.
#[test]
fn an_enter_before_the_agent_shows_anything_is_not_for_it() {
    let (app, hwnd) = new_session_with(&["claude"]);
    std::fs::write(app.agent("claude").with_file_name("slow.txt"), []).unwrap();
    app.type_text(hwnd, "fix the login");
    app.press_enter(hwnd);
    assert!(app.wait_asked(SHELL_START).is_some());
    thread::sleep(Duration::from_secs(1));
    app.press_enter(hwnd);
    thread::sleep(Duration::from_secs(1));
    assert_the_next_enter_is_the_first(&app, hwnd);
    app.close(hwnd);
}
