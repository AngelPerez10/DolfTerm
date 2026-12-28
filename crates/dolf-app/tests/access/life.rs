//! Without the focus, minimized, and at the end.

use std::thread;
use std::time::Duration;

use dolf_uiprobe::{self as ui_probe, AccessChange};

use super::common::access::{Reader, Seen};
use super::common::{Dolfterm, SC_RESTORE};

/// Security rule S20: any program of the user can be a client, and one that does not bring the
/// window to the front first gets nothing done.
#[test]
fn a_window_without_the_focus_ignores_what_is_asked() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    let reader = Reader::connect(&app, hwnd);
    let seen = reader.wait("the window", |s| s.find("new-tab").is_some());
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    reader.client.press(seen.one("new-tab")).unwrap();
    reader
        .client
        .set_value(seen.one("sidebar-search"), "typed")
        .unwrap();
    thread::sleep(Duration::from_millis(700));
    let now = reader.seen();
    assert_eq!(now.count("tab"), 1, "{now:?}");
    assert_eq!(now.one("sidebar-search").value.as_deref(), Some(""));
    // The same, with the focus.
    reader.press("new-tab", |s| s.count("tab") == 2);
    app.close(hwnd);
}

#[test]
fn the_caption_buttons_answer_even_minimized() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    let reader = Reader::connect(&app, hwnd);
    let maximized = |s: &Seen| s.one("maximize").name == "Restore";
    reader.press("maximize", maximized);
    reader.press("maximize", |s| !maximized(s));
    let hidden = |s: &Seen| s.one("tab").is("offscreen");
    reader.press("minimize", hidden);
    ui_probe::post_syscommand(hwnd, app.pid, SC_RESTORE).unwrap();
    reader.wait("the window did not come back", |s| !hidden(s));
    app.close(hwnd);
}

/// UI Automation calls the window from other threads while it closes: neither side waits for
/// the other.
#[test]
fn closing_with_a_client_that_listens_ends_the_app() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    let pid = app.pid;
    let reader = Reader::connect(&app, hwnd);
    let listener = reader.client.listen().unwrap();
    let seen = reader.press("new-tab", |s| s.find("prompt").is_some());
    let (heard, _) = listener.wait_for(
        &AccessChange::Children("tabs".to_owned()),
        Duration::from_secs(5),
    );
    assert!(!heard.is_empty(), "nothing was heard");
    let client = reader.client;
    ui_probe::post_focus(hwnd, pid).unwrap();
    client.press(seen.one("close")).unwrap();
    assert!(app.wait_exit().is_some());
    assert!(client.tree().is_err(), "a closed window answered");
    assert!(client.press(seen.one("close")).is_err());
}
