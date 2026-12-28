//! The places of the matches once the history is full, when every new line drops the oldest one.
#![allow(clippy::unwrap_used)]

use proptest::prelude::*;
use std::fmt::Write as _;
use std::time::{Duration, Instant};

use dolf_term::{
    GridSize, LiteralPattern, MatchPoint, Scroll, SearchScan, Terminal, TerminalConfig, TextMatch,
};

/// A terminal of 100 columns and 10 rows whose history holds `limit` lines, after `rows` lines
/// "row 0 end", "row 1 end"...
fn filled(limit: u32, rows: std::ops::Range<u32>) -> Terminal {
    let config = TerminalConfig {
        scrollback_lines: limit,
        ..Default::default()
    };
    let mut t = Terminal::new(GridSize::new(100, 10), &config);
    print(&mut t, rows);
    t
}

fn print(t: &mut Terminal, rows: std::ops::Range<u32>) {
    let mut text = String::new();
    for i in rows {
        write!(text, "row {i} end\r\n").unwrap();
    }
    t.advance(text.as_bytes());
}

fn new_scan(text: &str) -> SearchScan {
    SearchScan::new(LiteralPattern::new(text).unwrap())
}

fn finish(t: &Terminal, mut scan: SearchScan) -> Vec<TextMatch> {
    while !scan.is_done() {
        t.search_step(&mut scan);
    }
    scan.into_matches()
}

fn find(t: &Terminal, text: &str) -> Vec<TextMatch> {
    finish(t, new_scan(text))
}

/// The only place of `text`.
fn place(t: &Terminal, text: &str) -> MatchPoint {
    let found = find(t, text);
    assert_eq!(found.len(), 1, "{text}");
    found[0].start
}

#[test]
fn a_match_keeps_its_place_while_old_lines_are_dropped() {
    let mut t = filled(200, 0..500);
    assert_eq!(t.scrollback_len(), 200);
    let before = place(&t, "row 450 end");
    // Two at a time, and more at once than an output piece holds.
    for next in (500..520).step_by(2) {
        print(&mut t, next..next + 2);
    }
    assert_eq!(place(&t, "row 450 end"), before);
    print(&mut t, 520..620);
    assert_eq!(place(&t, "row 450 end"), before);
    assert!(place(&t, "row 451 end") > before);
}

#[test]
fn the_view_goes_to_a_match_found_before_the_last_output() {
    let mut t = filled(200, 0..500);
    let found = find(&t, "row 400 end")[0];
    print(&mut t, 500..550);
    assert!(t.show_match(found, 0));
    let screen = t.screen_text();
    assert!(screen.contains("row 400 end"), "{screen}");
    let row = found.start.line - t.first_visible_line();
    assert_eq!(row, 5, "in the middle");
    // The highlight goes by the same places.
    let shown = t.visible_matches(&LiteralPattern::new("row 400 end").unwrap());
    assert_eq!(shown, [found]);
}

#[test]
fn a_scan_reads_no_line_twice_while_the_history_moves() {
    // A step reads 655 lines of 100 columns: the first one, the rows 2355 to 2999.
    let mut t = filled(2_000, 0..3_000);
    let mut scan = new_scan("row 2400 end");
    t.search_step(&mut scan);
    assert_eq!((scan.matches().len(), scan.is_done()), (1, false));
    print(&mut t, 3_000..3_300);
    assert_eq!(finish(&t, scan).len(), 1);
}

#[test]
fn a_dropped_match_moves_no_view() {
    let mut t = filled(200, 0..500);
    let mut scan = new_scan("row 310 end");
    let found = find(&t, "row 310 end")[0];
    t.search_step(&mut scan);
    print(&mut t, 500..600);
    t.scroll(Scroll::Lines(20));
    let offset = t.display_offset();
    assert!(!t.show_match(found, 0));
    assert_eq!(t.display_offset(), offset);
    assert_eq!(find(&t, "row 310 end"), []);
}

#[test]
fn a_place_is_never_given_to_another_line() {
    // What the terminal is told, and why its lines cannot be counted one by one after it.
    let flood = "\x1b[9S".repeat(2_000);
    let cases = [
        ("the history is cleared", "\x1b[3J".to_owned()),
        ("the terminal is reset", "\x1bc".to_owned()),
        ("more lines than one piece may add", flood),
    ];
    for (what, output) in cases {
        let mut t = filled(200, 0..500);
        let last = place(&t, "row 499 end");
        t.advance(output.as_bytes());
        print(&mut t, 500..501);
        assert!(place(&t, "row 500 end") > last, "{what}");
        assert!(t.scrollback_len() <= 200, "{what}");
    }
}

#[test]
fn the_alternate_screen_leaves_the_places_of_the_history() {
    let mut t = filled(200, 0..500);
    let before = place(&t, "row 450 end");
    t.advance(b"\x1b[?1049h");
    t.advance("full screen\r\n".repeat(50).as_bytes());
    t.advance(b"\x1b[?1049l");
    print(&mut t, 500..505);
    assert_eq!(place(&t, "row 450 end"), before);
}

#[test]
fn a_synchronized_update_is_counted_when_it_ends_or_expires() {
    let mut t = filled(200, 0..500);
    let before = place(&t, "row 450 end");
    t.advance(b"\x1b[?2026h");
    print(&mut t, 500..520);
    assert_eq!(place(&t, "row 450 end"), before, "nothing is applied yet");
    t.advance(b"\x1b[?2026l");
    assert_eq!(place(&t, "row 519 end").line, before.line + 69);
    assert_eq!(place(&t, "row 450 end"), before);
    t.advance(b"\x1b[?2026h");
    print(&mut t, 520..540);
    t.flush_expired_sync(Instant::now() + Duration::from_secs(10));
    assert_eq!(place(&t, "row 539 end").line, before.line + 89);
    assert_eq!(place(&t, "row 450 end"), before);
}

#[test]
fn more_or_fewer_rows_change_no_place() {
    let mut t = filled(200, 0..500);
    let before = place(&t, "row 450 end");
    // Fewer rows push lines to the history, and more take them back.
    for rows in [4, 10, 30, 12] {
        t.resize(GridSize::new(100, rows));
        assert_eq!(place(&t, "row 450 end"), before, "{rows} rows");
        assert_eq!(place(&t, "row 499 end").line, before.line + 49);
    }
    print(&mut t, 500..510);
    assert_eq!(place(&t, "row 450 end"), before);
}

#[test]
fn rows_changed_behind_the_alternate_screen_change_no_place() {
    let mut t = filled(200, 0..500);
    let before = place(&t, "row 450 end");
    t.advance(b"\x1b[?1049h");
    // Six lines leave the full history, and then more than those come back to the screen.
    for rows in [4, 18] {
        t.resize(GridSize::new(100, rows));
    }
    t.advance(b"\x1b[?1049l");
    assert_eq!(place(&t, "row 450 end"), before);
    print(&mut t, 500..510);
    assert_eq!(place(&t, "row 450 end"), before);
}

#[test]
fn a_short_history_filled_at_once_is_numbered_anew() {
    // The first output pushes more lines than the history holds, from a screen with a match.
    let mut t = filled(20, 0..5);
    let before = place(&t, "row 4 end");
    let lines = "\n".repeat(900);
    t.advance(lines.as_bytes());
    print(&mut t, 5..6);
    assert!(place(&t, "row 5 end").line > before.line + 40);
}

/// Output that scrolls in every way but a clear, and changes of height.
fn step() -> impl Strategy<Value = Step> {
    let text = prop_oneof![
        (1..60_usize).prop_map(|n| "line\r\n".repeat(n)),
        (1..900_usize).prop_map(|n| "x".repeat(n)),
        (1..30_u8).prop_map(|n| format!("\x1b[{n}S")),
        (1..30_u8).prop_map(|n| format!("\x1b[{n}T")),
        (1..9_u8, 1..9_u8).prop_map(|(row, n)| format!("\x1b[{row}H\x1b[{n}M")),
        (1..9_u8, 1..9_u8).prop_map(|(row, n)| format!("\x1b[{row}H\x1b[{n}L")),
        (1..5_u8, 5..9_u8).prop_map(|(top, end)| format!("\x1b[{top};{end}r")),
        Just("\x1b[r".to_owned()),
        Just("\x1b[2J\x1b[H".to_owned()),
        Just("\x1b[?1049h".to_owned()),
        Just("\x1b[?1049l".to_owned()),
    ];
    prop_oneof![
        9 => text.prop_map(Step::Output),
        1 => (2..20_u16).prop_map(Step::Rows),
    ]
}

#[derive(Debug, Clone)]
enum Step {
    Output(String),
    Rows(u16),
}

proptest! {
    /// A history that never fills gives every line its number: a short one must give the same.
    #[test]
    fn a_full_history_numbers_its_lines_as_an_endless_one(
        steps in proptest::collection::vec(step(), 1..60)
    ) {
        let mut short = filled(120, 0..0);
        let mut endless = filled(100_000, 0..0);
        for step in steps {
            for t in [&mut short, &mut endless] {
                match &step {
                    Step::Output(text) => t.advance(text.as_bytes()),
                    Step::Rows(rows) => t.resize(GridSize::new(100, *rows)),
                }
            }
            // The alternate screen has no history, only the numbers of its rows.
            if endless.scrollback_len() > 0 {
                prop_assert_eq!(short.first_visible_line(), endless.first_visible_line());
            }
        }
    }
}
