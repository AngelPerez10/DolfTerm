//! The pointer over several panes: focus, separators, selection and the wheel.

use std::thread;
use std::time::Duration;

use dolf_render::RectF;
use dolf_ui::chrome::sidebar::{HEADER_H, ROW_H};

use super::{pane_rows, two_panes, wait_pane_rows};
use crate::common::{CLOSE_TAB, Dolfterm, FOCUS_LEFT, FOCUS_RIGHT, MK_LBUTTON, SPLIT_RIGHT};
use crate::support::{SHELL_START, changed_inside, wait_shell_ready, wait_tab_ready};
use dolf_uiprobe as ui_probe;

#[test]
fn click_focuses_the_pane_under_the_pointer() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    let panes = pane_rows(&app, hwnd);
    assert_eq!(panes.len(), 2, "{panes:?}");
    let left = panes[0];
    assert!(!left.focused && panes[1].focused, "{panes:?}");
    // A click (with the focus a real activation gives) in the middle of the left pane.
    app.chrome_click(hwnd, left.center());
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
    assert!(title.is_ok(), "title stayed {title:?}");
    // The keys go to the pane clicked.
    wait_tab_ready(&app, hwnd, "izq2");
    let panes = pane_rows(&app, hwnd);
    assert!(panes[0].focused && !panes[1].focused, "{panes:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[test]
fn an_unfocused_window_click_does_not_move_the_pane_focus() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    let left = pane_rows(&app, hwnd)[0];
    // As if the window were in the background (S20): a posted click focuses nothing.
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_click(hwnd, left.center());
    thread::sleep(Duration::from_millis(1000));
    let panes = pane_rows(&app, hwnd);
    assert!(!panes[0].focused && panes[1].focused, "{panes:?}");
    wait_tab_ready(&app, hwnd, "der2");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[test]
fn dragging_the_separator_resizes_both_panes() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    let before = pane_rows(&app, hwnd);
    let (left, right) = (before[0], before[1]);
    // The separator's line starts right after the left pane.
    let (x, y) = (left.rect.0 + left.rect.2, left.center().1);
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    app.left_down(hwnd, (x, y));
    app.mouse_move(hwnd, (x + 100, y), MK_LBUTTON);
    app.mouse_move(hwnd, (x + 200, y), MK_LBUTTON);
    app.left_up(hwnd, (x + 200, y));
    let after = wait_pane_rows(&app, hwnd, Duration::from_secs(5), |p| {
        p.len() == 2 && p[0].cols > left.cols && p[1].cols < right.cols
    });
    assert!(after.is_ok(), "before {before:?}, after {after:?}");
    let after = after.unwrap();
    assert_eq!(
        after[0].rect.2 + after[1].rect.2,
        left.rect.2 + right.rect.2
    );
    // A press on the separator moves no focus.
    assert!(after[1].focused, "{after:?}");
    // The drag ended with the release: a later move resizes nothing.
    app.mouse_move(hwnd, (x - 100, y), 0);
    thread::sleep(Duration::from_millis(500));
    let later = pane_rows(&app, hwnd);
    assert_eq!(later[0].cols, after[0].cols, "{later:?}");
    // Dragged far past the window's edge, the right pane keeps its 20 columns (E12).
    let x = after[0].rect.0 + after[0].rect.2;
    app.left_down(hwnd, (x, y));
    app.mouse_move(hwnd, (x + 3000, y), MK_LBUTTON);
    app.left_up(hwnd, (x + 3000, y));
    let edge = wait_pane_rows(&app, hwnd, Duration::from_secs(5), |p| p[1].cols == 20);
    assert!(edge.is_ok(), "{edge:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[test]
fn a_separator_drag_ends_on_cancel_focus_loss_or_its_pane_closing() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    let left = pane_rows(&app, hwnd)[0];
    assert!(!left.drag, "{left:?}");
    let at = (left.rect.0 + left.rect.2, left.center().1);
    let dragging = |app: &Dolfterm| {
        let rows = pane_rows(app, hwnd);
        assert!(rows.iter().all(|r| r.drag == rows[0].drag), "{rows:?}");
        rows[0].drag
    };
    // The capture is lost mid-drag (MouseCancel): the drag and its cursor end.
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    app.left_down(hwnd, at);
    assert!(dragging(&app), "the press on the separator started no drag");
    ui_probe::post_capture_lost(hwnd, app.pid).unwrap();
    assert!(!dragging(&app), "a lost capture kept the drag");
    app.left_up(hwnd, at);
    // The window loses the focus mid-drag.
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    app.left_down(hwnd, at);
    assert!(dragging(&app));
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    assert!(!dragging(&app), "a focus loss kept the drag");
    app.left_up(hwnd, at);
    // A pane of the dragged separator closes mid-drag: the separator is gone.
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    app.left_down(hwnd, at);
    assert!(dragging(&app));
    app.tab_command(hwnd, CLOSE_TAB);
    let one = wait_pane_rows(&app, hwnd, Duration::from_secs(8), |p| p.len() == 1);
    let one = one.expect("the pane did not close");
    assert!(
        !one[0].drag,
        "the drag went on without its separator: {one:?}"
    );
    app.left_up(hwnd, at);
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[test]
fn a_press_keeps_selecting_in_its_own_pane_over_another() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    app.type_text(hwnd, "cls&echo DOLFRIGHT\r");
    app.tab_command(hwnd, FOCUS_LEFT);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
    assert!(title.is_ok(), "title stayed {title:?}");
    app.type_text(hwnd, "cls&echo DOLFLEFT\r");
    app.tab_command(hwnd, FOCUS_RIGHT);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "der");
    assert!(title.is_ok(), "title stayed {title:?}");
    let right = pane_rows(&app, hwnd)[1];
    // From the left pane's first cell to row 0 near the right pane's far edge: the press
    // focuses the left pane, which keeps the button and clamps the selection to its own
    // row 0 (copied on release).
    let start = Dolfterm::first_cell(hwnd);
    let end = (right.rect.0 + right.rect.2 - 4, start.1);
    let clip = app.host_dir().join("clipboard.txt");
    // Until both shells have cleared their screens, row 0 holds something else: try again.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let copied = loop {
        ui_probe::post_focus(hwnd, app.pid).unwrap();
        app.left_down(hwnd, start);
        app.mouse_move(hwnd, (start.0 + 40, start.1), MK_LBUTTON);
        app.mouse_move(hwnd, end, MK_LBUTTON);
        app.left_up(hwnd, end);
        thread::sleep(Duration::from_millis(250));
        let text = std::fs::read_to_string(&clip).ok();
        if text.as_deref() == Some("DOLFLEFT") || std::time::Instant::now() >= deadline {
            break text;
        }
    };
    assert_eq!(copied.as_deref(), Some("DOLFLEFT"));
    let panes = pane_rows(&app, hwnd);
    assert!(panes[0].focused && !panes[1].focused, "{panes:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[test]
fn sidebar_has_one_row_per_pane_and_click_focuses_it() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    let panes = pane_rows(&app, hwnd);
    assert_eq!(panes.len(), 2, "{panes:?}");
    assert!(panes.iter().all(|p| p.tab == 0), "{panes:?}");
    assert_ne!(panes[0].pane, panes[1].pane);
    // Both panes started in the same folder: one group header, then the two rows.
    let list = app
        .chrome(hwnd, 1, true)
        .sidebar_parts
        .expect("the sidebar starts open")
        .list;
    let first = RectF {
        y: list.y + HEADER_H,
        h: ROW_H,
        ..list
    };
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, first));
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
    assert!(title.is_ok(), "title stayed {title:?}");
    let panes = pane_rows(&app, hwnd);
    assert!(panes[0].focused && !panes[1].focused, "{panes:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}

#[test]
fn wheel_over_an_unfocused_pane_scrolls_it() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    // History in the left pane, then the split: the right pane has the focus.
    app.type_text(hwnd, "for /l %i in (1,1,200) do @echo %i\r");
    wait_tab_ready(&app, hwnd, "izq");
    app.tab_command(hwnd, SPLIT_RIGHT);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "der");
    let left = pane_rows(&app, hwnd)[0];
    let live = app
        .wait_stable_capture(hwnd, Duration::from_millis(500), Duration::from_secs(10))
        .expect("the window did not settle");
    app.wheel_at(hwnd, left.center(), 120);
    let scrolled = app
        .wait_capture_other_than(hwnd, &live, Duration::from_secs(3))
        .expect("the wheel did not scroll the left pane");
    let scale = crate::common::scale(hwnd);
    #[allow(clippy::cast_precision_loss)]
    let (x, w) = (left.rect.0 as f32 / scale, left.rect.2 as f32 / scale);
    let pane = app.chrome(hwnd, 1, true).terminal;
    let left_dip = RectF { x, w, ..pane };
    assert!(
        changed_inside(hwnd, &live, &scrolled, left_dip),
        "the left pane did not scroll"
    );
    // The focus stayed on the right pane.
    let panes = pane_rows(&app, hwnd);
    assert!(!panes[0].focused && panes[1].focused, "{panes:?}");
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(1), |t| t == "der");
    assert!(title.is_ok(), "title is {title:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(8)).is_some());
}
