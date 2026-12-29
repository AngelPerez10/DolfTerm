//! A real UI Automation client that reads the text of a pane, in another thread of this process.

use std::sync::Arc;
use std::thread;
use std::time::Duration;

use dolf_uiprobe::{AccessChange, AccessClient, AccessElement, TextBy, TextCursor};
use dolf_window::{
    AccessFocus, AccessId, AccessLine, AccessNode, AccessRect, AccessRole, AccessSpot, AccessText,
    App, Control, Window, WindowEvent, run,
};

use super::support::{SENTINEL, TIMEOUT, hidden_window, post_marker};

const WAIT: Duration = Duration::from_secs(5);
/// Asks the window to show the next text.
const NEXT: u32 = 7;

fn text(first: u64, rows: &[&str], cursor: (u64, u16)) -> AccessText {
    let line = |(number, row): (u64, &&str)| AccessLine {
        number,
        text: (*row).to_owned(),
        starts: row
            .char_indices()
            .zip(0..)
            .map(|((b, _), c)| (b, c))
            .collect(),
        end: u16::try_from(row.chars().count()).unwrap(),
        wraps: false,
    };
    AccessText {
        lines: (first..).zip(rows).map(line).collect(),
        cursor: Some(AccessSpot {
            line: cursor.0,
            col: cursor.1,
        }),
        selection: Vec::new(),
        origin: (20.0, 30.0),
        cell: (10.0, 20.0),
        columns: 80,
        typed: 0,
        keys: 0,
        alternate: false,
        live: true,
    }
}

/// A pane that shows one text after another, when it is asked to.
struct Pane {
    texts: Vec<AccessText>,
    at: usize,
}

impl Pane {
    fn node(&self) -> AccessNode {
        AccessNode {
            rect: AccessRect {
                x: 16.0,
                y: 26.0,
                w: 170.0,
                h: 100.0,
            },
            focus: AccessFocus::Has,
            text: Some(Arc::new(self.texts[self.at].clone())),
            ..AccessNode::new(AccessId(1), AccessRole::Terminal, "terminal", "shell")
        }
    }
}

impl App for Pane {
    fn event(&mut self, window: &Window, event: WindowEvent) -> Control {
        match event {
            WindowEvent::AccessStarted => {}
            WindowEvent::Marker(NEXT) => self.at += 1,
            WindowEvent::Marker(SENTINEL | TIMEOUT) => return Control::Exit,
            _ => return Control::Idle,
        }
        window.publish_access(vec![self.node()]);
        Control::Idle
    }

    fn frame(&mut self, _window: &Window) -> Control {
        Control::Idle
    }

    fn frame_waitable(&self) -> Option<isize> {
        None
    }
}

/// Shows the first of `texts` while `client` works in another thread, with the pane and a way to
/// go on to the next one.
fn read(
    texts: Vec<AccessText>,
    client: impl FnOnce(&AccessClient, &AccessElement, &dyn Fn()) + Send + 'static,
) {
    let window = hidden_window();
    let hwnd = window.hwnd();
    let worker = thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let connected = AccessClient::connect(hwnd, std::process::id()).unwrap();
            let tree = connected.tree().unwrap();
            let pane = tree.iter().find(|e| e.tag == "terminal").unwrap();
            client(&connected, pane, &|| post_marker(hwnd, NEXT));
        }));
        post_marker(hwnd, SENTINEL);
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    });
    run(&window, &mut Pane { texts, at: 0 }).unwrap();
    drop(window);
    worker.join().unwrap();
}

#[test]
fn a_client_reads_the_text_by_any_unit() {
    let shown = text(4, &["$ git log", "", "fix it"], (6, 3));
    read(vec![shown], |client, pane, _| {
        let by = |unit| client.text(pane, unit).unwrap();
        assert_eq!(by(TextBy::All), ["$ git log\r\n\r\nfix it"]);
        assert_eq!(by(TextBy::Line), ["$ git log\r\n", "\r\n", "fix it"]);
        assert_eq!(by(TextBy::Paragraph).len(), 3);
        let words = ["$ ", "git ", "log", "\r\n", "\r\n", "fix ", "it"];
        assert_eq!(by(TextBy::Word), words);
        assert_eq!(by(TextBy::Character).len(), 17);
        let cursor = TextCursor {
            before: "fix".into(),
            after: " it".into(),
            active: true,
        };
        assert_eq!(client.cursor(pane).unwrap(), cursor);
        assert_eq!(client.selected(pane).unwrap(), [""]);
    });
}

#[test]
fn a_client_finds_a_text_and_where_it_is_drawn() {
    // The second row does not fit in the pane, which is cut there.
    let mut shown = text(0, &["one two", "a line that is too long"], (0, 0));
    let spot = |line, col| AccessSpot { line, col };
    shown.selection = vec![(spot(0, 4), spot(1, 1))];
    read(vec![shown], |client, pane, _| {
        assert_eq!(client.selected(pane).unwrap(), ["two\r\na"]);
        let found = client.find_text(pane, "TWO").unwrap();
        assert_eq!(found.text, "two");
        let [[left, top, width, height]] = found.rects[..] else {
            panic!("{:?}", found.rects);
        };
        // In DIPs from the pane: 4 to the first column and 4 columns of 10, at any scale.
        let [l, t, r, b] = pane.rect.map(f64::from);
        let scale = (r - l) / 170.0;
        let near = |a: f64, b: f64| (a - b).abs() <= 1.0;
        assert!(near(left - l, 44.0 * scale), "{found:?} in {:?}", pane.rect);
        assert!(near(top - t, 4.0 * scale) && near(width, 30.0 * scale));
        assert!(near(height, 20.0 * scale));
        // And back, from the middle of the word.
        #[allow(clippy::cast_possible_truncation)]
        let middle = ((left + width / 2.0) as i32, (top + height / 2.0) as i32);
        assert_eq!(
            client.word_at(pane, middle.0, middle.1).unwrap(),
            "two\r\n".trim_end()
        );
        let long = client.find_text(pane, "a line that is too long").unwrap();
        let [_, top, _, height] = long.rects[0];
        assert!(near(long.rects[0][0] + long.rects[0][2], r) && top + height <= b);
        assert!(client.find_text(pane, "three").is_err());
    });
}

#[test]
fn a_client_reads_a_block_row_by_row() {
    let mut shown = text(0, &["one two", "x", "six ten"], (0, 0));
    let spot = |line, col| AccessSpot { line, col };
    shown.selection = (0..3).map(|row| (spot(row, 4), spot(row, 7))).collect();
    read(vec![shown], |client, pane, _| {
        // The second row ends before the block.
        assert_eq!(client.selected(pane).unwrap(), ["two", "", "ten"]);
    });
}

#[test]
fn a_client_hears_the_output_and_reads_it_where_it_is_now() {
    let texts = vec![
        text(0, &["$ run", "one"], (1, 3)),
        text(0, &["$ run", "one", "two"], (2, 3)),
        // The first two lines went up out of the view.
        text(2, &["two", "three"], (3, 5)),
    ];
    read(texts, |client, pane, next| {
        let listener = client.listen().unwrap();
        let hears = |change: AccessChange| {
            let (seen, found) = listener.wait_for(&change, WAIT);
            assert!(found, "no {change:?} in {seen:?}");
        };
        let tag = || "terminal".to_owned();
        next();
        hears(AccessChange::Text(tag()));
        hears(AccessChange::Cursor(tag()));
        hears(AccessChange::Said("two".into()));
        next();
        hears(AccessChange::Said("three".into()));
        assert_eq!(
            client.text(pane, TextBy::Line).unwrap(),
            ["two\r\n", "three"]
        );
    });
}
