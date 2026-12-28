//! The chrome around the terminal, and what the grid draws in it.

use std::path::PathBuf;
use std::thread;
use std::time::Duration;

use dolf_render::RectF;
use dolf_ui::chrome::theme::{SIDEBAR_W, SURFACE_2, TAB_ACTIVE};
use dolf_uiprobe as ui_probe;

use super::common;
use super::common::Dolfterm;
use super::input::select_until;
use super::support::{SHELL_START, changed_inside, near_color, pixel, wait_file, wait_shell_ready};

#[test]
fn chrome_is_drawn_around_the_terminal() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    let before = app
        .wait_stable_capture(hwnd, Duration::from_millis(500), Duration::from_secs(10))
        .expect("the window did not settle");
    let l = app.chrome(hwnd, 1, true);
    let s = common::scale(hwnd);
    // Just right of the sidebar separator, near the top: the fill of the active tab, which the
    // terminal (black) never draws.
    let tab = (common::px(SIDEBAR_W * s) + 1, 10);
    assert!(
        near_color(pixel(&before, tab), TAB_ACTIVE.0),
        "{:06x}",
        pixel(&before, tab)
    );
    // The New session button of the sidebar.
    let parts = l.sidebar_parts.expect("the sidebar starts open");
    let button = (
        common::px((parts.new_session.x + 4.0) * s),
        common::px((parts.new_session.y + parts.new_session.h / 2.0) * s),
    );
    assert!(
        near_color(pixel(&before, button), SURFACE_2.0),
        "{:06x}",
        pixel(&before, button)
    );
    // The prompt is drawn in the pane: typing changes it there, and only there.
    app.type_text(hwnd, "echo x");
    let after = app
        .wait_capture_other_than(hwnd, &before, Duration::from_secs(5))
        .expect("typing changed nothing");
    let after = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(5))
        .unwrap_or(after);
    assert!(changed_inside(hwnd, &before, &after, l.terminal));
    let sidebar = l.sidebar.expect("the sidebar starts open");
    assert!(
        !changed_inside(hwnd, &before, &after, sidebar),
        "the terminal drew over the sidebar"
    );
    app.type_text(hwnd, "\rexit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[cfg(debug_assertions)]
#[test]
fn sidebar_toggle_moves_the_pane() {
    let mut app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.window();
    wait_shell_ready(&app, hwnd);
    let l = app.chrome(hwnd, 1, true);
    app.chrome_click(hwnd, Dolfterm::center_px(hwnd, l.sidebar_toggle));
    app.type_text(hwnd, "cls&echo DOLFMARK\r");
    // With the sidebar closed, the first cell is where the sidebar was.
    let at = Dolfterm::first_cell_with(hwnd, false);
    let copied = select_until(
        &app,
        || {
            for _ in 0..3 {
                app.left_click(hwnd, at);
            }
        },
        |t| t == Some("DOLFMARK"),
    );
    assert_eq!(copied.as_deref(), Some("DOLFMARK"));
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}

#[test]
fn caption_buttons_hit_test_through_the_app() {
    const HTCAPTION: u32 = 2;
    const HTMAXBUTTON: u32 = 9;
    const HTCLOSE: u32 = 20;
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    let l = app.chrome(hwnd, 1, true);
    let hit = |r: RectF| {
        let p = ui_probe::client_to_screen(hwnd, app.pid, Dolfterm::center_px(hwnd, r)).unwrap();
        ui_probe::nc_hit_test(hwnd, app.pid, p).unwrap()
    };
    assert_eq!(hit(l.caption[1]), HTMAXBUTTON);
    assert_eq!(hit(l.caption[2]), HTCLOSE);
    // The free space between the new-tab button and the right icons drags the window.
    let free = RectF {
        x: l.new_tab.x + l.new_tab.w + 20.0,
        w: 4.0,
        ..l.new_tab
    };
    assert_eq!(hit(free), HTCAPTION);
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
}

/// How many frames 20 moves of the pointer over the same tab presented.
fn presents_of_a_hover() -> u64 {
    const MARK: &str = "DolfTerm.MetricsMark";
    let metrics = tempfile::tempdir().unwrap();
    let mut app = Dolfterm::launch(&["--metrics-dir", metrics.path().to_str().unwrap()]);
    let hwnd = app.window();
    assert!(
        wait_file(&metrics.path().join("ready"), SHELL_START),
        "no ready file"
    );
    app.wait_stable_capture(hwnd, Duration::from_millis(700), Duration::from_secs(10))
        .expect("the window did not settle");
    let tab = app.chrome(hwnd, 1, true).tabs[0];
    ui_probe::post_registered(hwnd, app.pid, MARK, 0).unwrap();
    for i in 0..20_u8 {
        // Over the left half of the tab, away from its close square: the same element.
        let x = tab.x + 6.0 + 4.0 * f32::from(i);
        let at = Dolfterm::center_px(hwnd, RectF { x, w: 0.0, ..tab });
        app.mouse_move(hwnd, at, 0);
    }
    thread::sleep(Duration::from_millis(500));
    ui_probe::post_registered(hwnd, app.pid, MARK, 1).unwrap();
    thread::sleep(Duration::from_millis(100));
    ui_probe::post_close(hwnd, app.pid).unwrap();
    assert!(app.wait_exit(Duration::from_secs(6)).is_some());
    let text = std::fs::read_to_string(metrics.path().join("metrics.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["idle_presents"].as_u64().unwrap()
}

/// The hover takes a frame and then the window rests. That each move over the same element asks
/// for none is `hover_redraws_only_when_it_changes`, next to `Chrome`: here they are too close
/// together to tell.
#[test]
fn hover_does_not_redraw_when_unchanged() {
    // The real pointer is elsewhere, so Windows says that it left after a posted move; now and
    // then it does it between two of them, and the next one is another hover.
    let mut seen = Vec::new();
    while seen.last().is_none_or(|&presents| presents > 1) {
        assert!(seen.len() < 5, "{seen:?} presents for one hover change");
        seen.push(presents_of_a_hover());
    }
}

// Block and box glyphs (U+2500..U+259F) are drawn by hand so that cells tile without seams.

/// Claude Code's block-art mascot, as it prints it.
const MASCOT: [&str; 3] = [" ▐▛███▜▌", "▝▜█████▛▘", "  ▘▘ ▝▝"];

/// Writes `shot` as a 32-bit top-down BMP (`DOLF_E2E_CAPTURE_DIR` keeps it for a report).
pub(super) fn write_bmp(path: &std::path::Path, shot: &ui_probe::Capture) {
    let size = u32::try_from(shot.bgra.len()).unwrap();
    let mut out = Vec::with_capacity(54 + shot.bgra.len());
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + size).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&i32::try_from(shot.width).unwrap().to_le_bytes());
    // A negative height: rows top to bottom, as captured.
    out.extend_from_slice(&(-i32::try_from(shot.height).unwrap()).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    for v in [0u32, size, 2835, 2835, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&shot.bgra);
    std::fs::write(path, out).unwrap();
}

#[test]
fn claude_mascot_renders_without_seams() {
    let mut app = Dolfterm::launch(&[]);
    let hwnd = app.window();
    assert!(app.wait_child("cmd.exe", SHELL_START).is_some());
    let text = MASCOT.join("\r\n") + "\r\n";
    std::fs::write(app.work_dir().join("mascot.txt"), text).unwrap();
    // UTF-8 output code page (on a line of its own: cmd applies it from the next line on),
    // then the mascot at the top of a cleared screen.
    app.type_text(hwnd, "chcp 65001>nul\r");
    app.type_text(hwnd, "cls&type mascot.txt&title DOLFMASCOT\r");
    let title = Dolfterm::wait_title(hwnd, SHELL_START, |t| t == "DOLFMASCOT");
    assert!(title.is_ok(), "the shell did not answer: {title:?}");
    let shot = app
        .wait_stable_capture(hwnd, Duration::from_millis(300), Duration::from_secs(5))
        .expect("the window did not settle");
    if let Some(dir) = std::env::var_os("DOLF_E2E_CAPTURE_DIR") {
        write_bmp(&PathBuf::from(dir).join("claude_mascot.bmp"), &shot);
    }

    let m = dolf_render::TextSystem::new()
        .unwrap()
        .cell_metrics(&dolf_render::FontSpec::terminal(ui_probe::window_dpi(hwnd)))
        .unwrap();
    let (cw, ch) = (common::px(m.width_px), common::px(m.height_px));
    let (first_x, first_y) = Dolfterm::first_cell(hwnd);
    let (x0, y0) = (first_x - 3, first_y - 3);
    // Foreground #e5e5e5 on the dark terminal background.
    let lit = |x: i32, y: i32| (0..3).all(|k| ((pixel(&shot, (x, y)) >> (8 * k)) & 0xFF) >= 0x80);
    // Every pixel of a rectangle (cells, 1 px inside its outer edges: only the seams between
    // its cells matter) is foreground.
    let solid = |xs: std::ops::Range<i32>, ys: std::ops::Range<i32>, what: &str| {
        let holes: Vec<(i32, i32)> = ys
            .flat_map(|y| xs.clone().map(move |x| (x, y)))
            .filter(|&(x, y)| !lit(x, y))
            .collect();
        assert!(
            holes.is_empty(),
            "{what}: {} background pixels, first {:?}",
            holes.len(),
            &holes[..holes.len().min(8)]
        );
    };
    // "███" of row 0 (columns 3-5) over "█████" of row 1: no line between the rows.
    solid(
        x0 + 3 * cw + 1..x0 + 6 * cw - 1,
        y0 + 1..y0 + 2 * ch - 1,
        "rows 0-1, columns 3-5",
    );
    // Row 1, columns 2-6: no line between the columns.
    solid(
        x0 + 2 * cw + 1..x0 + 7 * cw - 1,
        y0 + ch + 1..y0 + 2 * ch - 1,
        "row 1, columns 2-6",
    );
    // The top half of row 0 from the middle of '▐' (column 1) to the middle of '▌' (column 7).
    solid(
        x0 + cw + cw / 2 + 1..x0 + 7 * cw + cw / 2 - 1,
        y0 + 1..y0 + ch / 2 - 1,
        "top of row 0",
    );
    app.type_text(hwnd, "exit\r");
    assert!(app.wait_exit(Duration::from_secs(5)).is_some());
}
