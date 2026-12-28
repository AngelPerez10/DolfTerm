//! Tests of the bar's state: when a search runs, whose result is taken and what is highlighted.

use super::*;
use dolf_term::{GridSize, Terminal, TerminalConfig};
use dolf_window::{KeyInput, KeyMods};

fn bar(text: &str) -> SearchBar {
    let anchor = MatchPoint { line: 1000, col: 0 };
    let mut bar = SearchBar::new(PaneId(1), SessionId(1), anchor);
    bar.field.insert(text);
    bar
}

fn at(line: u32) -> TextMatch {
    let start = MatchPoint { line, col: 0 };
    TextMatch { start, end: start }
}

fn found(generation: u64, lines: &[u32]) -> Found {
    Found {
        generation,
        matches: lines.iter().map(|&l| at(l)).collect(),
        truncated: false,
    }
}

#[test]
fn only_a_new_pattern_is_searched() {
    let mut b = bar("cargo");
    assert!(b.edited());
    assert!(!b.edited(), "the same text");
    // The same text in another case is the same search.
    b.field.clear();
    b.field.insert("CARGO");
    assert!(!b.edited());
    b.field.insert(" test");
    assert!(b.edited());
    b.begin(1, Reason::Pattern, Instant::now());
    b.on_found(found(1, &[5]));
    // Emptied: nothing to search, and no matches left.
    b.field.clear();
    assert!(!b.edited());
    assert!(b.pattern().is_none());
    assert_eq!(b.matches.label(), "");
}

#[test]
fn the_result_of_a_replaced_search_is_dropped() {
    let mut b = bar("a");
    b.edited();
    let now = Instant::now();
    b.begin(1, Reason::Pattern, now);
    b.begin(2, Reason::Pattern, now);
    assert_eq!(b.on_found(found(1, &[5])), None);
    assert_eq!(b.on_found(found(2, &[7, 5])), Some(Reason::Pattern));
    assert_eq!(b.matches.label(), "1 of 2");
    assert_eq!(b.on_found(found(2, &[1])), None, "only once");
}

#[test]
fn output_searches_again_at_most_every_250_ms() {
    let mut b = bar("a");
    let start = Instant::now();
    b.on_change();
    assert_eq!(b.due(start), None, "without a pattern nothing runs");
    b.edited();
    b.begin(1, Reason::Pattern, start);
    assert_eq!(b.due(start), None, "nothing changed");
    b.on_change();
    assert_eq!(b.due(start), None, "a search is running");
    b.on_found(found(1, &[5]));
    let soon = start + Duration::from_millis(100);
    assert_eq!(b.due(soon), Some(start + REFRESH));
    let late = start + Duration::from_secs(2);
    assert_eq!(b.due(late), Some(late));
    b.begin(2, Reason::Output, late);
    assert_eq!(b.on_found(found(2, &[9, 5])), Some(Reason::Output));
    assert_eq!(b.due(late), None, "at rest");
    assert_eq!(b.matches.label(), "2 of 2", "still on the same match");
}

#[test]
fn a_search_that_cannot_start_is_not_tried_again_on_its_own() {
    let mut b = bar("a");
    let now = Instant::now();
    b.edited();
    b.on_change();
    assert_eq!(b.due(now), Some(now));
    b.give_up();
    assert_eq!(b.due(now), None);
    b.on_change();
    assert_eq!(b.due(now), Some(now), "new output tries again");
}

#[test]
fn the_keys_of_the_bar() {
    let key = |vk, mods, repeat| {
        bar_key(&KeyInput {
            vk,
            scan: 0,
            mods,
            repeat,
            base_char: None,
            extended: false,
            control: 0,
            unicode: None,
        })
    };
    let none = KeyMods::default();
    let shift = KeyMods {
        shift: true,
        ..none
    };
    let ctrl = KeyMods { ctrl: true, ..none };
    let (enter, escape, f3) = (0x0D, 0x1B, 0x72);
    for vk in [enter, f3] {
        // Held, it goes on.
        assert_eq!(key(vk, none, true), Some(BarKey::Step(Step::Older)));
        assert_eq!(key(vk, shift, false), Some(BarKey::Step(Step::Newer)));
        assert_eq!(key(vk, ctrl, false), None);
    }
    assert_eq!(key(escape, none, false), Some(BarKey::Close));
    assert_eq!(key(escape, none, true), None, "held since before");
}

#[test]
fn the_visible_matches_are_painted() {
    let mut term = Terminal::new(GridSize::new(10, 3), &TerminalConfig::default());
    term.advance(b"cargo\r\nx Cargo");
    let mut frame = RenderFrame::default();
    term.render_into(&mut frame);
    let plain = frame.cells[0].bg;
    let mut b = bar("cargo");
    b.highlight(&term, &mut frame);
    assert_eq!(frame.cells[0].bg, plain, "not searched yet");
    b.edited();
    b.highlight(&term, &mut frame);
    let painted: Vec<usize> = (0..30).filter(|&i| frame.cells[i].bg != plain).collect();
    assert_eq!(painted, [0, 1, 2, 3, 4, 12, 13, 14, 15, 16]);
}

#[test]
fn debug_never_shows_the_text() {
    let mut b = bar("secret");
    b.edited();
    assert!(!format!("{b:?}").contains("secret"));
}
