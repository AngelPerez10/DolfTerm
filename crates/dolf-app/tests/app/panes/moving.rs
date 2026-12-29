//! Dragging a pane by its header to another place of its tab (E17).

use std::thread;
use std::time::Duration;

use dolf_render::RectF;

use super::header::header_of;
use super::{PaneRow, pane_rows, two_panes, wait_pane_rows};
use crate::common::{Dolfterm, MK_LBUTTON, VK_ESCAPE};
use crate::support::{SHELL_START, keep_capture, wait_tab_ready};
use dolf_uiprobe as ui_probe;

const SHOWN: Duration = Duration::from_secs(5);

/// The logo of the header of `row`: its free part starts there.
fn grip(hwnd: isize, row: &PaneRow) -> (i32, i32) {
    let header = header_of(hwnd, row);
    Dolfterm::center_px(hwnd, RectF { w: 40.0, ..header })
}

/// A point near the bottom edge of `row`.
fn bottom(row: &PaneRow) -> (i32, i32) {
    let (x, y, w, h) = row.rect;
    (x + w / 2, y + h - 12)
}

/// Presses `from` as in a focused window and takes the pointer to `to`, without releasing it.
fn drag(app: &Dolfterm, hwnd: isize, from: (i32, i32), to: (i32, i32)) {
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    app.left_down(hwnd, from);
    app.mouse_move(hwnd, (from.0 + 30, from.1 + 10), MK_LBUTTON);
    app.mouse_move(hwnd, to, MK_LBUTTON);
}

#[test]
fn a_pane_goes_where_its_header_is_dropped() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    let before = pane_rows(&app, hwnd);
    let (left, right) = (before[0], before[1]);

    // A hand that shakes does not move it: it is a press, which gives it the focus.
    let from = grip(hwnd, &left);
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    app.left_down(hwnd, from);
    app.mouse_move(hwnd, (from.0 + 2, from.1 + 2), MK_LBUTTON);
    app.left_up(hwnd, (from.0 + 2, from.1 + 2));
    let same = wait_pane_rows(&app, hwnd, SHOWN, |p| p[0].focused).expect("no focus");
    assert_eq!((same[0].rect, same[1].rect), (left.rect, right.rect));

    drag(&app, hwnd, from, bottom(&right));
    thread::sleep(Duration::from_millis(300));
    keep_capture(&app, hwnd, "pane-drag.bmp");
    app.left_up(hwnd, bottom(&right));
    let moved = wait_pane_rows(&app, hwnd, SHOWN, |p| p[0].pane == right.pane);
    let moved = moved.expect("the pane did not move");
    assert_eq!(moved[1].pane, left.pane, "{moved:?}");
    assert!(moved[1].focused && moved[1].rect.1 > moved[0].rect.1);
    // One over the other, they have all the width.
    assert_eq!(moved[0].rect.2, left.rect.2 + 1 + right.rect.2);
    assert_eq!(moved[0].rect.2, moved[1].rect.2);
    // They are the same shells, and the keys go to the one that moved.
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "abajo");

    // In the middle of the other, they change places.
    drag(&app, hwnd, grip(hwnd, &moved[1]), moved[0].center());
    app.left_up(hwnd, moved[0].center());
    let swapped = wait_pane_rows(&app, hwnd, SHOWN, |p| p[0].pane == left.pane);
    let swapped = swapped.expect("the panes did not change places");
    assert_eq!(
        (swapped[0].rect, swapped[1].rect),
        (moved[0].rect, moved[1].rect)
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

#[test]
fn a_drag_that_does_not_end_well_leaves_everything_as_it_was() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    let before = pane_rows(&app, hwnd);
    let (left, right) = (before[0], before[1]);
    let from = grip(hwnd, &left);
    let unmoved = |why: &str| {
        app.left_up(hwnd, bottom(&right));
        thread::sleep(Duration::from_millis(400));
        let now = pane_rows(&app, hwnd);
        let rects = |rows: &[PaneRow]| rows.iter().map(|r| (r.pane, r.rect)).collect::<Vec<_>>();
        assert_eq!(rects(&now), rects(&before), "{why}");
    };
    // In the background (S20) it does not start.
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_down(hwnd, from);
    app.mouse_move(hwnd, bottom(&right), MK_LBUTTON);
    unmoved("a drag without the focus");
    // Esc is of the drag: what was written is still there.
    drag(&app, hwnd, from, bottom(&right));
    app.type_text(hwnd, "title izq2");
    ui_probe::post_key(hwnd, app.pid, VK_ESCAPE).unwrap();
    unmoved("Esc");
    app.type_text(hwnd, "\r");
    let title = Dolfterm::wait_title(hwnd, SHOWN, |t| t == "izq2");
    assert!(title.is_ok(), "Esc got to the shell: {title:?}");
    // The focus goes to another window.
    drag(&app, hwnd, from, bottom(&right));
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    unmoved("the focus was lost");

    // The shell of the one that is dragged ends.
    drag(&app, hwnd, from, bottom(&right));
    app.type_text(hwnd, "exit\r");
    let one = wait_pane_rows(&app, hwnd, SHOWN, |p| p.len() == 1).expect("it did not close");
    app.left_up(hwnd, bottom(&right));
    thread::sleep(Duration::from_millis(400));
    assert_eq!(one[0].pane, right.pane);
    wait_tab_ready(&app, hwnd, "sola");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}
