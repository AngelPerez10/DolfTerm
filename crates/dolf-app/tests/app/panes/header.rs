//! The header of each pane (E17): its buttons, a press on it and a pane with the whole tab.

use std::thread;
use std::time::Duration;

use dolf_render::RectF;
use dolf_ui::chrome::theme::PANE_HEADER_H;
use dolf_ui::{HeaderButton, HeaderMode, header_button};

use super::{PaneRow, pane_rows, two_panes, wait_pane_rows};
use crate::common::{Dolfterm, FOCUS_LEFT, FOCUS_RIGHT, MAXIMIZE, MK_LBUTTON, scale};
use crate::support::{SHELL_START, changed_inside, wait_shell_ready, wait_tab_ready};
use dolf_uiprobe as ui_probe;

const SHOWN: Duration = Duration::from_secs(5);

/// The header over the content of `row`, in DIPs.
pub(super) fn header_of(hwnd: isize, row: &PaneRow) -> RectF {
    #[allow(clippy::cast_precision_loss)]
    let dip = |v: i32| v as f32 / scale(hwnd);
    RectF {
        x: dip(row.rect.0),
        y: dip(row.rect.1) - PANE_HEADER_H,
        w: dip(row.rect.2),
        h: PANE_HEADER_H,
    }
}

/// The client pixel in the middle of `button` in the header of `row`.
fn button_at(hwnd: isize, row: &PaneRow, mode: HeaderMode, button: HeaderButton) -> (i32, i32) {
    let place = header_button(header_of(hwnd, row), mode, button).expect("no such button");
    Dolfterm::center_px(hwnd, place)
}

fn focused(rows: &[PaneRow]) -> u64 {
    rows.iter().find(|row| row.focused).unwrap().pane
}

#[test]
fn the_buttons_split_and_close_the_pane_they_are_on() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    wait_tab_ready(&app, hwnd, "izq");
    let only = pane_rows(&app, hwnd)[0];
    let right = button_at(hwnd, &only, HeaderMode::Single, HeaderButton::SplitRight);
    app.chrome_click(hwnd, right);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "der");
    let two = pane_rows(&app, hwnd);
    assert!(two[1].focused && two[0].pane == only.pane, "{two:?}");

    // The left one has not the focus: it is split all the same, and the new pane takes it.
    let down = button_at(hwnd, &two[0], HeaderMode::Split, HeaderButton::SplitDown);
    app.chrome_click(hwnd, down);
    let three = wait_pane_rows(&app, hwnd, SHOWN, |p| p.len() == 3 && p[1].focused);
    let three = three.expect("the left pane was not split");
    assert_eq!(three[0].pane, two[0].pane, "{three:?}");
    assert_eq!(three[2].pane, two[1].pane, "{three:?}");
    assert_eq!(three[2].rect, two[1].rect, "the right one stays as it was");
    assert_eq!(three[0].rect.0, three[1].rect.0, "{three:?}");
    assert_eq!(app.wait_children("cmd.exe", 3, SHELL_START), Ok(()));

    // Released out of the button, it does nothing.
    let close = button_at(hwnd, &three[2], HeaderMode::Split, HeaderButton::Close);
    ui_probe::post_focus(hwnd, app.pid).unwrap();
    app.left_down(hwnd, close);
    app.mouse_move(hwnd, three[2].center(), MK_LBUTTON);
    app.left_up(hwnd, three[2].center());
    thread::sleep(Duration::from_millis(500));
    let same = pane_rows(&app, hwnd);
    assert_eq!((same.len(), focused(&same)), (3, three[1].pane), "{same:?}");
    // Over it, that pane closes, and the focus stays where it was.
    app.chrome_click(hwnd, close);
    let left = wait_pane_rows(&app, hwnd, SHOWN, |p| p.len() == 2);
    let left = left.expect("the right pane did not close");
    assert_eq!(focused(&left), three[1].pane, "{left:?}");
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

#[test]
fn a_press_on_a_header_focuses_its_pane() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    let rows = pane_rows(&app, hwnd);
    let (left, right) = (rows[0], rows[1]);
    let header = header_of(hwnd, &left);
    let free = Dolfterm::center_px(hwnd, RectF { w: 40.0, ..header });
    let close = button_at(hwnd, &left, HeaderMode::Split, HeaderButton::Close);
    // As if the window were in the background (S20): a posted click does nothing.
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.left_click(hwnd, free);
    app.left_click(hwnd, close);
    thread::sleep(Duration::from_millis(500));
    let same = pane_rows(&app, hwnd);
    assert_eq!((same.len(), focused(&same)), (2, right.pane), "{same:?}");

    app.chrome_click(hwnd, free);
    let title = Dolfterm::wait_title(hwnd, SHOWN, |t| t == "izq");
    assert!(title.is_ok(), "title stayed {title:?}");
    // The keys go to it, and nothing of the press did.
    wait_tab_ready(&app, hwnd, "izq2");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

#[test]
fn a_maximized_pane_covers_the_others_and_they_go_on() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    let rows = pane_rows(&app, hwnd);
    let (left, right) = (rows[0], rows[1]);
    let before = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), SHOWN)
        .expect("the window did not settle");
    // The right pane writes later, when it is not seen.
    app.type_text(hwnd, "timeout /t 4 /nobreak > nul & title FIN & echo FIN\r");
    let maximize = button_at(hwnd, &left, HeaderMode::Split, HeaderButton::Maximize);
    app.chrome_click(hwnd, maximize);
    let max = wait_pane_rows(&app, hwnd, SHOWN, |p| p[0].cols > left.cols);
    let max = max.expect("the left pane did not grow");
    assert!(max[0].focused, "{max:?}");
    assert_eq!(max[0].rect.2, left.rect.2 + 1 + right.rect.2, "{max:?}");
    assert_eq!(max[1].cols, right.cols, "its application saw a resize");
    // Time for the output, while it is behind.
    thread::sleep(Duration::from_secs(6));

    // The same button, now at the end of a wider header, takes it back to its place.
    let restore = button_at(hwnd, &max[0], HeaderMode::Maximized, HeaderButton::Maximize);
    app.chrome_click(hwnd, restore);
    let back = wait_pane_rows(&app, hwnd, SHOWN, |p| p[0].cols == left.cols);
    let back = back.expect("the left pane was not restored");
    assert_eq!((back[0].rect, back[1].rect), (left.rect, right.rect));
    let after = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), SHOWN)
        .expect("the window did not settle");
    let mut shown = header_of(hwnd, &right);
    shown.y += PANE_HEADER_H;
    shown.h = 200.0;
    assert!(
        changed_inside(hwnd, &before, &after, shown),
        "what the right pane wrote behind is not seen"
    );

    // With the keys, and another pane restores it.
    app.tab_command(hwnd, MAXIMIZE);
    let max = wait_pane_rows(&app, hwnd, SHOWN, |p| p[0].cols > left.cols);
    assert!(max.is_ok(), "{max:?}");
    app.tab_command(hwnd, FOCUS_RIGHT);
    let back = wait_pane_rows(&app, hwnd, SHOWN, |p| {
        p[0].cols == left.cols && p[1].focused
    });
    assert!(back.is_ok(), "{back:?}");
    // The maximized one closes: the other has the tab.
    app.tab_command(hwnd, FOCUS_LEFT);
    app.tab_command(hwnd, MAXIMIZE);
    let max = wait_pane_rows(&app, hwnd, SHOWN, |p| p[0].cols > left.cols);
    let max = max.expect("the left pane did not grow");
    let close = button_at(hwnd, &max[0], HeaderMode::Maximized, HeaderButton::Close);
    app.chrome_click(hwnd, close);
    let one = wait_pane_rows(&app, hwnd, SHOWN, |p| p.len() == 1).expect("it did not close");
    assert_eq!((one[0].pane, one[0].rect), (right.pane, max[0].rect));
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

/// Each button moves when the panes do: a second click in the same place is not for the one that
/// came under it.
#[test]
fn a_second_click_does_not_press_what_came_under_the_pointer() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    wait_tab_ready(&app, hwnd, "arriba");
    let only = pane_rows(&app, hwnd)[0];
    let down = button_at(hwnd, &only, HeaderMode::Single, HeaderButton::SplitDown);
    app.chrome_click(hwnd, down);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "abajo");
    let two = pane_rows(&app, hwnd);
    let close = button_at(hwnd, &two[0], HeaderMode::Split, HeaderButton::Close);
    assert_eq!(close, down, "the button that would close it is there now");

    app.chrome_click(hwnd, down);
    thread::sleep(Duration::from_millis(500));
    let same = pane_rows(&app, hwnd);
    assert_eq!((same.len(), focused(&same)), (2, two[1].pane), "{same:?}");

    // The pointer goes away and comes back: now it is for that button. The other pane is alone
    // then, and the button that splits it is under the pointer.
    app.mouse_move(hwnd, two[0].center(), 0);
    app.mouse_move(hwnd, close, 0);
    app.chrome_click(hwnd, close);
    let one = wait_pane_rows(&app, hwnd, SHOWN, |p| p.len() == 1).expect("it did not close");
    assert_eq!(one[0].pane, two[1].pane);
    app.chrome_click(hwnd, close);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(pane_rows(&app, hwnd).len(), 1);
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}
