//! End-to-end tests of the other text fields (New session's prompt and the sidebar's search) and
//! of the tooltips.
#![cfg(debug_assertions)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use common::SHELL_START;
use common::fields::REST_ON_PLUS;
use common::{Dolfterm, NEW_TAB, VK_ESCAPE, tab_title};
use dolf_ui::{ChromeHit, StatusFilter};
use dolf_uiprobe as ui_probe;

/// Opens the New session view and waits for it.
fn open_new_session(app: &Dolfterm, hwnd: isize) {
    app.tab_command(hwnd, NEW_TAB);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "New session");
    assert!(title.is_ok(), "{title:?}");
}

#[test]
fn the_prompt_is_edited_and_sent_to_nobody() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    open_new_session(&app, hwnd);
    app.type_text(hwnd, "title LEAKED / ñandú");
    app.wait_fields(hwnd, "the prompt did not take the text", |f| {
        f.focus() == "prompt" && f.num("prompt") == 20
    });
    app.keep_capture(hwnd, "new-session-prompt.bmp");
    // Enter would give it to an agent, and there is none: the text stays to be edited.
    app.press_enter(hwnd);
    app.type_text(hwnd, "!");
    app.wait_fields(hwnd, "Enter took the prompt", |f| f.num("prompt") == 21);
    // Open terminal gives nothing of it to its shell.
    app.chrome_click(hwnd, app.new_session_points(hwnd, 2).open_terminal);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    app.run_title(hwnd, "CLEAN");
    app.close(hwnd);
}

#[test]
fn the_sidebar_search_filters_and_gives_the_keys_back() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    app.run_title(hwnd, "alpha");
    open_new_session(&app, hwnd);
    app.enter_new_session(hwnd);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    app.run_title(hwnd, "beta");
    let layout = app.chrome(hwnd, 2, true);
    let button = |hit| layout.button_rect(hit, 1).unwrap();
    let search = layout.sidebar_parts.unwrap().search;
    app.click_focused(hwnd, "the click did not give it the focus", search, |f| {
        f.focus() == "sidebar" && f.num("rows") == 2
    });
    app.type_text(hwnd, "ALPH");
    app.wait_fields(hwnd, "it did not filter", |f| {
        f.num("sidebar") == 4 && f.num("rows") == 1
    });
    app.keep_capture(hwnd, "sidebar-filter.bmp");

    // Esc empties it, and then gives the keys back to the shell.
    ui_probe::post_key(hwnd, app.pid, VK_ESCAPE).unwrap();
    app.wait_fields(hwnd, "Esc did not empty it", |f| {
        f.focus() == "sidebar" && f.num("sidebar") == 0 && f.num("rows") == 2
    });
    ui_probe::post_key(hwnd, app.pid, VK_ESCAPE).unwrap();
    app.wait_fields(hwnd, "Esc did not leave it", |f| f.focus() == "none");
    app.run_title(hwnd, "gamma");

    // Nothing works: Working hides every row, and All shows them again.
    let working = button(ChromeHit::Status(StatusFilter::Working));
    app.click_focused(hwnd, "Working did not filter", working, |f| {
        f.num("rows") == 0
    });
    app.keep_capture(hwnd, "sidebar-working.bmp");
    let all = button(ChromeHit::Status(StatusFilter::All));
    app.click_focused(hwnd, "All did not show the rows", all, |f| {
        f.num("rows") == 2
    });

    // In a view, `/` goes to the search and is not typed in it.
    let usage = button(ChromeHit::Usage);
    app.click_focused(hwnd, "Agent usage did not open", usage, |_| {
        tab_title(&ui_probe::window_text(hwnd)) == "Agent usage"
    });
    app.type_text(hwnd, "/");
    app.wait_fields(hwnd, "`/` did not give it the focus", |f| {
        f.focus() == "sidebar" && f.num("sidebar") == 0
    });
    app.close(hwnd);
}

#[test]
fn a_tooltip_shows_after_the_pointer_rests() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    let rest = || app.tab_command(hwnd, REST_ON_PLUS);
    app.act_focused(hwnd, "no tooltip", rest, |f| f.num("tip") == 1);
    app.keep_capture(hwnd, "tooltip.bmp");
    // A key hides it.
    app.type_text(hwnd, "x");
    ui_probe::post_key(hwnd, app.pid, VK_ESCAPE).unwrap();
    app.wait_fields(hwnd, "the tooltip stayed", |f| f.num("tip") == 0);
    app.close(hwnd);
}
