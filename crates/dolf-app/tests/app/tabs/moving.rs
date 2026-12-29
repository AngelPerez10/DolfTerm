//! Dragging a tab along the title bar (E18).

use std::thread;
use std::time::Duration;

use dolf_uiprobe as ui_probe;

use crate::common::{Dolfterm, MK_LBUTTON, NEXT_TAB, VK_ESCAPE};
use crate::support::{keep_capture, two_titled_tabs, wait_tab_ready};

const SHOWN: Duration = Duration::from_secs(5);

/// Clicks the tab in the place `slot` and expects its title.
fn assert_tab(app: &Dolfterm, hwnd: isize, slot: usize, title: &str) {
    let tab = app.chrome(hwnd, 2, true).tabs[slot];
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, tab));
    let got = Dolfterm::wait_title(hwnd, SHOWN, |t| t == title);
    assert!(got.is_ok(), "the tab {slot} is {got:?}, not {title}");
}

#[test]
fn a_tab_goes_where_it_is_dragged() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_titled_tabs(&app, hwnd);
    let tabs = app.chrome(hwnd, 2, true).tabs;
    let (first, second) = (
        Dolfterm::center_px(hwnd, tabs[0]),
        Dolfterm::center_px(hwnd, tabs[1]),
    );
    let press = |at: (i32, i32)| {
        ui_probe::post_focus(hwnd, app.pid).unwrap();
        app.left_down(hwnd, at);
    };

    // `uno` is behind: the drag shows it and takes it to the right of `dos`.
    press(first);
    app.mouse_move(hwnd, (first.0 + 40, first.1), MK_LBUTTON);
    app.mouse_move(hwnd, (second.0 - 30, second.1), MK_LBUTTON);
    let title = Dolfterm::wait_title(hwnd, SHOWN, |t| t == "uno");
    assert!(title.is_ok(), "title stayed {title:?}");
    thread::sleep(Duration::from_millis(300));
    keep_capture(&app, hwnd, "tab-drag.bmp");
    app.left_up(hwnd, (second.0 - 30, second.1));
    assert_tab(&app, hwnd, 0, "dos");
    assert_tab(&app, hwnd, 1, "uno");
    // The keys go to the shell of the tab that is shown.
    wait_tab_ready(&app, hwnd, "uno2");

    // Esc puts it back, and the release then does nothing.
    press(second);
    app.mouse_move(hwnd, first, MK_LBUTTON);
    ui_probe::post_key(hwnd, app.pid, VK_ESCAPE).unwrap();
    app.left_up(hwnd, first);
    assert_tab(&app, hwnd, 0, "dos");
    assert_tab(&app, hwnd, 1, "uno2");
    // So does another window that takes the focus.
    press(second);
    app.mouse_move(hwnd, first, MK_LBUTTON);
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_up(hwnd, first);
    assert_tab(&app, hwnd, 0, "dos");
    // And another tab that comes to the front: `dos`, so the other one is looked at first.
    press(second);
    app.mouse_move(hwnd, first, MK_LBUTTON);
    app.tab_command(hwnd, NEXT_TAB);
    app.left_up(hwnd, first);
    let title = Dolfterm::wait_title(hwnd, SHOWN, |t| t == "dos");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert_tab(&app, hwnd, 1, "uno2");
    assert_tab(&app, hwnd, 0, "dos");
    // A hand that shakes still clicks.
    press(second);
    app.mouse_move(hwnd, (second.0 + 2, second.1), MK_LBUTTON);
    app.left_up(hwnd, (second.0 + 2, second.1));
    let title = Dolfterm::wait_title(hwnd, SHOWN, |t| t == "uno2");
    assert!(title.is_ok(), "it was not activated: {title:?}");
    assert_tab(&app, hwnd, 0, "dos");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}
