//! End-to-end tests of the search of the scrollback (`Ctrl+Shift+F`, opened with a test command
//! because posted keys carry no modifiers). What is typed in the bar never reaches the shell.
#![cfg(debug_assertions)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::thread;
use std::time::Duration;

use common::fields::{FIND, VK_F3};
use common::{Dolfterm, SPLIT_RIGHT, VK_ESCAPE, VK_RETURN};
use dolf_ui::{SearchBarLayout, SearchHit};
use dolf_uiprobe as ui_probe;

/// Opens the search bar and types `text` in it.
fn search(app: &Dolfterm, hwnd: isize, text: &str) {
    app.tab_command(hwnd, FIND);
    app.wait_fields(hwnd, "the bar did not open", |f| {
        f.focus() == "search" && f.num("search") == 1
    });
    app.type_text(hwnd, text);
    // Each letter is a search that starts from the first match: what comes next waits for the
    // last one.
    let typed = i64::try_from(text.chars().count()).unwrap();
    app.wait_fields(hwnd, "the search did not end", |f| {
        f.num("pattern") == typed && f.num("searching") == 0
    });
}

#[test]
fn the_bar_finds_shows_and_gives_the_keys_back() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    // Four matches: two in the command line and two in what it prints, then scrolled away.
    app.type_text(hwnd, "echo needle one&echo NEEDLE two\r");
    app.type_text(hwnd, "for /l %i in (1,1,120) do @echo row %i\r");
    app.run_title(hwnd, "SCROLLED");
    search(&app, hwnd, "needle");
    let first = app.wait_fields(hwnd, "no matches", |f| {
        f.num("matches") == 4 && f.num("current") == 1
    });
    assert!(
        first.num("offset") > 0,
        "the history did not scroll: {first:?}"
    );
    app.keep_capture(hwnd, "search-bar.bmp");

    // Enter and F3 go back in the history; the previous button, forward.
    ui_probe::post_key(hwnd, app.pid, VK_RETURN).unwrap();
    app.wait_fields(hwnd, "Enter", |f| f.num("current") == 2);
    ui_probe::post_key(hwnd, app.pid, VK_F3).unwrap();
    app.wait_fields(hwnd, "F3", |f| f.num("current") == 3);
    let bar = SearchBarLayout::compute(common::content(&app.chrome(hwnd, 1, true)));
    let previous = bar.rect_of(SearchHit::Previous);
    app.click_focused(hwnd, "the previous button", previous, |f| {
        f.num("current") == 2
    });

    ui_probe::post_key(hwnd, app.pid, VK_ESCAPE).unwrap();
    app.wait_fields(hwnd, "Esc did not close the bar", |f| {
        f.num("search") == 0 && f.focus() == "none"
    });
    // Had the bar's text reached the shell, this line would be another command.
    app.run_title(hwnd, "AFTER");
    app.close(hwnd);
}

#[test]
fn an_open_bar_draws_nothing_at_rest() {
    const MARK: &str = "DolfTerm.MetricsMark";
    let metrics = tempfile::tempdir().unwrap();
    let args = ["--metrics-dir", metrics.path().to_str().unwrap()];
    let app = Dolfterm::launch_with_test_host_and(None, &args);
    let hwnd = app.ready_window();
    search(&app, hwnd, "ready");
    app.wait_fields(hwnd, "no matches", |f| f.num("matches") > 0);
    app.wait_stable_capture(hwnd, Duration::from_millis(700), Duration::from_secs(10))
        .expect("the window did not settle");
    ui_probe::post_registered(hwnd, app.pid, MARK, 0).unwrap();
    thread::sleep(Duration::from_secs(2));
    ui_probe::post_registered(hwnd, app.pid, MARK, 1).unwrap();
    thread::sleep(Duration::from_millis(100));
    app.close(hwnd);
    let text = std::fs::read_to_string(metrics.path().join("metrics.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    // One is allowed: another test's window may take the focus, and the caret goes.
    let presents = v["idle_presents"].as_u64().unwrap();
    assert!(presents <= 1, "{presents} presents at rest: {v}");
}

#[test]
fn new_output_is_searched_while_the_bar_is_open() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    app.type_text(hwnd, "timeout /t 4 /nobreak>nul&echo needle\r");
    search(&app, hwnd, "needle");
    app.wait_fields(hwnd, "the command line was not found", |f| {
        f.num("matches") == 1
    });
    // The shell prints the second one on its own.
    let now = app.wait_fields(hwnd, "the new output was not searched", |f| {
        f.num("matches") == 2
    });
    assert_eq!(now.num("current"), 2, "it left its match: {now:?}");
    assert_eq!(now.focus(), "search");

    // Another pane takes the focus: the bar closes and the keys are the pane's.
    app.tab_command(hwnd, SPLIT_RIGHT);
    app.wait_fields(hwnd, "the bar stayed open", |f| {
        f.num("search") == 0 && f.focus() == "none"
    });
    app.run_title(hwnd, "SPLIT");
    app.close(hwnd);
}
