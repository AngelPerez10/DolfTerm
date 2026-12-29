//! End-to-end tests of the keys that go down in a text field and are still held when the keys are
//! a shell's again: nothing of them reaches it (security rule S27).
#![cfg(debug_assertions)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::{Duration, Instant};

use common::fields::FIND;
use common::{Dolfterm, SPLIT_RIGHT};
use dolf_uiprobe::{self as ui_probe, KeyStep};

/// A letter key, whose character is printable.
const VK_X: u16 = 0x58;
const VK_RETURN: u16 = 0x0D;

/// Posts one step of the key and waits until the window handles it: the character of a posted key
/// goes behind what is already in the queue, and that of a real one comes before anything else.
fn press(app: &Dolfterm, hwnd: isize, step: KeyStep) {
    press_key(app, hwnd, VK_X, step);
}

fn press_key(app: &Dolfterm, hwnd: isize, vk: u16, step: KeyStep) {
    ui_probe::post_key_event(hwnd, app.pid, vk, step).unwrap();
    app.wait_fields(hwnd, "the window does not answer", |f| f.focus() != "?");
}

/// Repeats the held key, as the keyboard does.
fn repeat(app: &Dolfterm, hwnd: isize, times: usize) {
    for _ in 0..times {
        press(app, hwnd, KeyStep::Repeat);
    }
}

#[test]
fn a_letter_held_in_a_field_never_reaches_the_shell() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    let layout = app.chrome(hwnd, 1, true);
    let search = layout.sidebar_parts.unwrap().search;
    app.click_focused(hwnd, "the click did not give it the focus", search, |f| {
        f.focus() == "sidebar"
    });
    press(&app, hwnd, KeyStep::Down);
    repeat(&app, hwnd, 2);
    app.wait_fields(hwnd, "the field did not take the key", |f| {
        f.num("sidebar") == 3
    });
    // A click on the shell while the key is still down.
    app.click_focused(
        hwnd,
        "the click did not leave the field",
        layout.terminal,
        |f| f.focus() == "none",
    );
    repeat(&app, hwnd, 5);
    press(&app, hwnd, KeyStep::Up);
    // Any `x` before it would make this line another command.
    app.run_title(hwnd, "HELD");
    // The next press is the shell's.
    app.type_text(hwnd, "title ");
    press(&app, hwnd, KeyStep::Down);
    press(&app, hwnd, KeyStep::Up);
    app.type_text(hwnd, "\r");
    let own = Dolfterm::wait_title(hwnd, Duration::from_secs(10), |t| {
        t.eq_ignore_ascii_case("x")
    });
    assert!(own.is_ok(), "{own:?}");
    app.close(hwnd);
}

#[test]
fn a_key_held_while_the_searched_shell_ends_does_not_reach_the_next_pane() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    app.tab_command(hwnd, SPLIT_RIGHT);
    assert_eq!(
        app.wait_children("cmd.exe", 2, Duration::from_secs(10)),
        Ok(())
    );
    app.run_title(hwnd, "RIGHT");
    app.type_text(hwnd, "timeout /t 3 /nobreak>nul&exit\r");
    app.tab_command(hwnd, FIND);
    app.wait_fields(hwnd, "the bar did not open", |f| f.focus() == "search");
    press(&app, hwnd, KeyStep::Down);
    let deadline = Instant::now() + Duration::from_secs(15);
    while app.fields(hwnd).num("search") != 0 {
        assert!(Instant::now() < deadline, "the shell did not end");
        repeat(&app, hwnd, 3);
    }
    // The pane at the left has the keys now, with the key still down.
    repeat(&app, hwnd, 5);
    press(&app, hwnd, KeyStep::Up);
    app.run_title(hwnd, "LEFT");
    app.close(hwnd);
}

/// Enter held after `exit`: its repeats would run what is half written in the next pane.
#[test]
fn enter_held_while_its_shell_ends_runs_nothing_in_the_next_pane() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    app.type_text(hwnd, "title RAN");
    app.tab_command(hwnd, SPLIT_RIGHT);
    assert_eq!(
        app.wait_children("cmd.exe", 2, Duration::from_secs(10)),
        Ok(())
    );
    app.run_title(hwnd, "RIGHT");
    app.type_text(hwnd, "exit");
    press_key(&app, hwnd, VK_RETURN, KeyStep::Down);
    assert_eq!(
        app.wait_children("cmd.exe", 1, Duration::from_secs(10)),
        Ok(())
    );
    let left = Dolfterm::wait_title(hwnd, Duration::from_secs(10), |t| t != "RIGHT");
    assert!(left.is_ok(), "{left:?}");
    for _ in 0..5 {
        press_key(&app, hwnd, VK_RETURN, KeyStep::Repeat);
    }
    press_key(&app, hwnd, VK_RETURN, KeyStep::Up);
    let ran = Dolfterm::wait_title(hwnd, Duration::from_secs(2), |t| t == "RAN");
    assert!(ran.is_err(), "the held Enter ran the command");
    // A new press is the pane's own.
    press_key(&app, hwnd, VK_RETURN, KeyStep::Down);
    press_key(&app, hwnd, VK_RETURN, KeyStep::Up);
    let ran = Dolfterm::wait_title(hwnd, Duration::from_secs(10), |t| t == "RAN");
    assert!(ran.is_ok(), "{ran:?}");
    app.close(hwnd);
}

#[test]
fn alt_and_a_letter_write_nothing_in_a_field() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    app.tab_command(hwnd, FIND);
    app.wait_fields(hwnd, "the bar did not open", |f| f.focus() == "search");
    press(&app, hwnd, KeyStep::AltDown);
    press(&app, hwnd, KeyStep::Up);
    press(&app, hwnd, KeyStep::Down);
    press(&app, hwnd, KeyStep::Up);
    let now = app.wait_fields(hwnd, "the plain letter was not typed", |f| {
        f.num("pattern") > 0
    });
    assert_eq!(now.num("pattern"), 1, "Alt+x was typed too: {now:?}");
    app.close(hwnd);
}
