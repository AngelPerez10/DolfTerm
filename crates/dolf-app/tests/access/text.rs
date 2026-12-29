//! What a screen reader reads of a terminal, and what it is told to say.

use std::time::Duration;

use dolf_uiprobe::{self as ui_probe, AccessChange, TextBy};

use super::common::Dolfterm;
use super::common::access::Reader;

const HEARD: Duration = Duration::from_secs(5);

#[test]
fn a_terminal_is_read_by_lines_and_its_output_is_said() {
    let app = Dolfterm::launch_with_test_host(None);
    let hwnd = app.ready_window();
    let reader = Reader::connect(&app, hwnd);
    let listener = reader.client.listen().unwrap();
    let seen = reader.focused("the terminal", |s| s.focused() == Some("terminal"));
    let pane = seen.one("terminal");

    // A command, whose output the shell writes in lines of its own.
    app.type_text(hwnd, "echo first word& echo second line\r");
    let output = "first word\nsecond line";
    let said = |heard: &[AccessChange]| {
        heard
            .iter()
            .any(|c| matches!(c, AccessChange::Said(text) if text.contains("second line")))
    };
    let deadline = std::time::Instant::now() + HEARD;
    let mut heard = Vec::new();
    while !said(&heard) && std::time::Instant::now() < deadline {
        let (some, _) = listener.wait_for(
            &AccessChange::Text("terminal".into()),
            Duration::from_millis(200),
        );
        heard.extend(some);
    }
    let spoken: Vec<&str> = heard
        .iter()
        .filter_map(|c| match c {
            AccessChange::Said(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    let spoken = spoken.join("\n");
    assert!(spoken.contains(output), "{heard:?}");
    // What was typed is said by the screen reader, key by key.
    assert!(!spoken.contains("echo"), "{spoken}");

    let lines = reader.client.text(pane, TextBy::Line).unwrap();
    let at = lines.iter().position(|l| l == "first word\r\n");
    let at = at.unwrap_or_else(|| panic!("{lines:?}"));
    assert_eq!(lines[at + 1], "second line\r\n");
    // The prompt comes after the output that was said.
    let deadline = std::time::Instant::now() + HEARD;
    let mut cursor = reader.client.cursor(pane).unwrap();
    while !cursor.before.ends_with('>') && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        cursor = reader.client.cursor(pane).unwrap();
    }
    assert!(cursor.active && cursor.before.ends_with('>'), "{cursor:?}");
    // It is drawn inside of its pane.
    let found = reader.client.find_text(pane, "second line").unwrap();
    let [l, t, r, b] = pane.rect.map(f64::from);
    for [left, top, width, height] in found.rects {
        assert!(left >= l && top >= t && left + width <= r && top + height <= b);
    }
    // Nothing of it goes to the log.
    assert!(!app.log_text().contains("second line"));
    ui_probe::post_kill_focus(hwnd, app.pid).unwrap();
    app.close(hwnd);
}
