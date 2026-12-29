//! Split panes (E12). The pane commands go through the debug-only `"DolfTerm.TestCommand"` hook
//! like the tab commands: `Alt+Shift` chords cannot be posted (the modifiers are read with
//! `GetKeyState`).
#![cfg(debug_assertions)]

mod header;
mod moving;
mod pointer;

use std::thread;
use std::time::Duration;

use dolf_render::RectF;
use dolf_ui::chrome::theme::PANE_HEADER_H;

use super::common::{
    self, CLOSE_TAB, Dolfterm, FOCUS_DOWN, FOCUS_LEFT, FOCUS_RIGHT, FOCUS_UP, SPLIT_DOWN,
    SPLIT_RIGHT,
};
use crate::support::{
    SHELL_START, changed_inside, keep_capture, open_new_session_view, pick_folder_in_view, rows,
    wait_shell_ready, wait_tab_ready,
};
use dolf_uiprobe as ui_probe;

/// One pane's row of the debug dump (test command 5).
#[derive(Debug, Clone, Copy)]
struct PaneRow {
    tab: usize,
    pane: u64,
    focused: bool,
    cols: u16,
    /// The pane's rectangle in client pixels: x, y, w, h.
    rect: (i32, i32, i32, i32),
    /// A separator drag is active in the window.
    drag: bool,
}

impl PaneRow {
    fn parse(line: &str) -> PaneRow {
        let field = |key: &str| {
            line.split_whitespace()
                .find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))
                .unwrap_or_else(|| panic!("no {key} in {line:?}"))
        };
        let r: Vec<i32> = field("rect")
            .split(',')
            .map(|v| v.parse().unwrap())
            .collect();
        PaneRow {
            tab: field("tab").parse().unwrap(),
            pane: field("pane").parse().unwrap(),
            focused: field("focused") == "1",
            cols: field("cols").parse().unwrap(),
            rect: (r[0], r[1], r[2], r[3]),
            drag: field("drag") == "1",
        }
    }

    fn center(&self) -> (i32, i32) {
        let (x, y, w, h) = self.rect;
        (x + w / 2, y + h / 2)
    }
}

/// The sidebar rows now, one per pane in reading order.
fn pane_rows(app: &Dolfterm, hwnd: isize) -> Vec<PaneRow> {
    rows(app, hwnd)
        .expect("the rows were not written")
        .iter()
        .map(|l| PaneRow::parse(l))
        .collect()
}

/// Waits up to `timeout` for the pane rows to satisfy `pred`; returns the last ones.
fn wait_pane_rows(
    app: &Dolfterm,
    hwnd: isize,
    timeout: Duration,
    pred: impl Fn(&[PaneRow]) -> bool,
) -> Result<Vec<PaneRow>, Vec<PaneRow>> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let now = pane_rows(app, hwnd);
        if pred(&now) {
            return Ok(now);
        }
        if std::time::Instant::now() >= deadline {
            return Err(now);
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// A shell titled `izq`, split to the right: a second shell titled `der` in the new pane,
/// which has the focus.
fn two_panes(app: &Dolfterm, hwnd: isize) {
    wait_shell_ready(app, hwnd);
    wait_tab_ready(app, hwnd, "izq");
    app.tab_command(hwnd, SPLIT_RIGHT);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(app, hwnd, "der");
}

#[test]
fn split_right_starts_a_second_shell_side_by_side() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    app.type_text(hwnd, "echo right pane\r");
    thread::sleep(Duration::from_millis(500));
    keep_capture(&app, hwnd, "task-5-panes.bmp");
    // Alt+Left: the left pane has the focus again, and the tab shows its title.
    app.tab_command(hwnd, FOCUS_LEFT);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
    assert!(title.is_ok(), "title stayed {title:?}");
    // Typing goes to the focused pane.
    wait_tab_ready(&app, hwnd, "izq2");
    app.tab_command(hwnd, FOCUS_RIGHT);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "der");
    assert!(title.is_ok(), "title stayed {title:?}");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

#[test]
fn closing_a_pane_keeps_the_tab_and_focuses_the_sibling() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    // Ctrl+Shift+W closes the focused pane only.
    app.tab_command(hwnd, CLOSE_TAB);
    assert_eq!(
        app.wait_children("cmd.exe", 1, Duration::from_secs(8)),
        Ok(())
    );
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert!(app.is_running(), "closing a pane closed the window");
    // The pane left takes the keys, and closing it now closes the window.
    wait_tab_ready(&app, hwnd, "solo");
    app.tab_command(hwnd, CLOSE_TAB);
    let status = app
        .wait_exit()
        .expect("closing the last pane did not close the window");
    assert_eq!(status.code(), Some(0));
}

#[test]
fn exit_in_one_pane_collapses_it() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    app.type_text(hwnd, "exit\r");
    assert_eq!(
        app.wait_children("cmd.exe", 1, Duration::from_secs(8)),
        Ok(())
    );
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
    assert!(title.is_ok(), "title stayed {title:?}");
    assert!(app.is_running(), "a pane's exit closed the window");
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit().is_some());
}

#[test]
fn unfocused_visible_pane_renders_its_output() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    // About five seconds of silence, then output, while the left pane has the focus.
    app.type_text(hwnd, "timeout /t 5 /nobreak > nul & echo FIN\r");
    app.tab_command(hwnd, FOCUS_LEFT);
    let title = Dolfterm::wait_title(hwnd, Duration::from_secs(5), |t| t == "izq");
    assert!(title.is_ok(), "title stayed {title:?}");
    let before = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(2))
        .expect("the window did not settle");
    let pane = common::content(&app.chrome(hwnd, 1, true));
    let right = RectF {
        x: pane.x + pane.w / 2.0 + 2.0,
        w: pane.w / 2.0 - 2.0,
        ..pane
    };
    thread::sleep(Duration::from_secs(7));
    let after = ui_probe::capture_client(hwnd, app.pid).unwrap();
    assert!(
        changed_inside(hwnd, &before, &after, right),
        "the right pane's output was not drawn while it had no focus"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

#[test]
fn eight_panes_is_the_limit() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    // Four quadrants, then each split again to the right: 2 rows of 4 panes.
    for cmd in [
        SPLIT_RIGHT, // A | B, focus B
        SPLIT_DOWN,  // B over C, focus C
        FOCUS_LEFT,  // A
        SPLIT_DOWN,  // A over D, focus D
        SPLIT_RIGHT, // D | E, focus E
        FOCUS_UP,    // A
        SPLIT_RIGHT, // A | F, focus F
        FOCUS_RIGHT, // B
        SPLIT_RIGHT, // B | G, focus G
        FOCUS_DOWN,  // C
        SPLIT_RIGHT, // C | H, focus H
    ] {
        app.tab_command(hwnd, cmd);
    }
    assert_eq!(
        app.wait_children("cmd.exe", 8, Duration::from_secs(20)),
        Ok(())
    );
    // A ninth pane is refused by the cap alone: H (a quarter of the width, half the
    // height) still has room for a split down, which the minimum would allow.
    app.tab_command(hwnd, SPLIT_DOWN);
    thread::sleep(Duration::from_secs(2));
    assert_eq!(app.count_children("cmd.exe"), 8);
    assert!(app.is_running());
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

#[test]
fn a_split_down_stacks_two_panes_beside_the_first() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    two_panes(&app, hwnd);
    app.tab_command(hwnd, SPLIT_DOWN);
    assert_eq!(app.wait_children("cmd.exe", 3, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "abajo");
    app.type_text(hwnd, "echo bottom pane\r");
    let panes = wait_pane_rows(&app, hwnd, Duration::from_secs(5), |p| p.len() == 3);
    let panes = panes.expect("three rows");
    let (left, top, bottom) = (panes[0], panes[1], panes[2]);
    // The left pane keeps the whole height; the right half is split top and bottom, with a
    // 1 px line and the header of the bottom one between them, which has the focus.
    let header = common::px(PANE_HEADER_H * common::scale(hwnd));
    assert_eq!(top.rect.0, bottom.rect.0, "{panes:?}");
    let below = top.rect.1 + top.rect.3 + 1 + header;
    assert_eq!(below, bottom.rect.1, "{panes:?}");
    let both = top.rect.3 + 1 + header + bottom.rect.3;
    assert_eq!(left.rect.3, both, "{panes:?}");
    assert!(bottom.focused && !top.focused && !left.focused, "{panes:?}");
    thread::sleep(Duration::from_millis(500));
    keep_capture(&app, hwnd, "task-6-panes.bmp");
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

#[test]
fn a_split_starts_in_the_focused_panes_folder() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    // A second tab in another folder than the configured one (the fallback).
    let picked = tempfile::tempdir().unwrap();
    std::fs::write(picked.path().join("marker.txt"), "x").unwrap();
    open_new_session_view(&app, hwnd);
    pick_folder_in_view(&app, hwnd, picked.path());
    app.chrome_click(hwnd, app.new_session_points(hwnd, 2).open_terminal);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    wait_tab_ready(&app, hwnd, "dos");
    app.tab_command(hwnd, SPLIT_RIGHT);
    assert_eq!(app.wait_children("cmd.exe", 3, SHELL_START), Ok(()));
    // The new pane (focused) runs in the picked folder.
    app.type_text(hwnd, "if exist marker.txt title OK\r");
    let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "OK");
    assert!(
        title.is_ok(),
        "the new pane is not in the folder: {title:?}"
    );
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit().is_some());
}

/// The shell says where it is, so a split follows it and not the folder it started in.
#[test]
fn a_split_starts_where_the_shell_went() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    std::fs::create_dir(app.work_dir().join("deeper")).unwrap();
    app.type_text(hwnd, "cd deeper\r");
    // Its next prompt says the folder, before the title of the command after it.
    wait_tab_ready(&app, hwnd, "MOVED");
    app.tab_command(hwnd, SPLIT_RIGHT);
    assert_eq!(app.wait_children("cmd.exe", 2, SHELL_START), Ok(()));
    app.type_text(hwnd, "for %i in (.) do title %~nxi\r");
    let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "deeper");
    assert!(title.is_ok(), "the new pane is elsewhere: {title:?}");
}
