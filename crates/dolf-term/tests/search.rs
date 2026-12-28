//! The literal search of the history: what matches, in which order, in bounded steps, and how the
//! view follows a match.
#![allow(clippy::unwrap_used)]

use std::fmt::Write as _;

use dolf_term::{
    GridSize, LiteralPattern, MAX_LITERAL_CHARS, MAX_SEARCH_MATCHES, MatchPoint, Scroll,
    SearchScan, Terminal, TerminalConfig, TextMatch,
};

fn terminal(cols: u16, rows: u16, scrollback: u32) -> Terminal {
    Terminal::new(
        GridSize::new(cols, rows),
        &TerminalConfig {
            scrollback_lines: scrollback,
            ..Default::default()
        },
    )
}

fn pattern(text: &str) -> LiteralPattern {
    LiteralPattern::new(text).unwrap()
}

/// Runs a whole scan and returns it with its number of steps.
fn scan(t: &Terminal, text: &str) -> (SearchScan, usize) {
    let mut scan = SearchScan::new(pattern(text));
    let mut steps = 0;
    while !scan.is_done() {
        t.search_step(&mut scan);
        steps += 1;
    }
    (scan, steps)
}

/// The cells of every match as `(line, col, line, col)`, from the newest.
fn found(t: &Terminal, text: &str) -> Vec<(u32, u16, u32, u16)> {
    scan(t, text).0.matches().iter().map(cells).collect()
}

fn cells(m: &TextMatch) -> (u32, u16, u32, u16) {
    (m.start.line, m.start.col, m.end.line, m.end.col)
}

#[test]
fn finds_every_match_from_the_newest_to_the_oldest() {
    let mut t = terminal(20, 3, 100);
    t.advance(b"one two one\r\nnothing\r\n\r\n\r\n  one");
    assert_eq!(t.scrollback_len(), 2);
    assert_eq!(
        found(&t, "one"),
        [(4, 2, 4, 4), (0, 8, 0, 10), (0, 0, 0, 2)]
    );
    assert_eq!(found(&t, "three"), []);
}

#[test]
fn case_is_ignored_and_the_text_is_literal() {
    let mut t = terminal(30, 3, 10);
    t.advance("Error ERROR a.c abc [x]* \u{c1}RBOL".as_bytes());
    assert_eq!(found(&t, "eRRor").len(), 2);
    assert_eq!(found(&t, "a.c"), [(0, 12, 0, 14)]);
    assert_eq!(found(&t, "[X]*").len(), 1);
    assert_eq!(found(&t, "\u{e1}rbol").len(), 1);
    // No accent folding, and nothing special about a backslash.
    assert_eq!(found(&t, "arbol").len(), 0);
    assert_eq!(found(&t, "\\w").len(), 0);
}

#[test]
fn a_match_goes_on_through_a_wrapped_line_but_not_a_line_break() {
    let mut t = terminal(5, 4, 10);
    t.advance(b"abcdefgh\r\nabc\r\ndef");
    assert_eq!(found(&t, "defg"), [(0, 3, 1, 1)]);
    assert_eq!(found(&t, "cdef"), [(0, 2, 1, 0)]);
    assert_eq!(found(&t, "abcdef"), [(0, 0, 1, 0)]);
}

#[test]
fn matches_do_not_overlap() {
    let mut t = terminal(20, 2, 10);
    t.advance(b"aaaaa ababab");
    assert_eq!(found(&t, "aa"), [(0, 2, 0, 3), (0, 0, 0, 1)]);
    assert_eq!(found(&t, "abab"), [(0, 6, 0, 9)]);
    // A false start that is itself the beginning of the match.
    let mut t = terminal(20, 2, 10);
    t.advance(b"aabaabaac");
    assert_eq!(found(&t, "aabaac"), [(0, 3, 0, 8)]);
}

#[test]
fn wide_characters_and_accents_match_whole() {
    let mut t = terminal(20, 2, 10);
    t.advance("a\u{65e5}\u{672c}b e\u{301}x".as_bytes());
    assert_eq!(found(&t, "\u{65e5}\u{672c}"), [(0, 1, 0, 4)]);
    assert_eq!(found(&t, "\u{672c}b"), [(0, 3, 0, 5)]);
    assert_eq!(found(&t, "e\u{301}x"), [(0, 7, 0, 8)]);
}

#[test]
fn a_wide_character_that_wrapped_still_matches() {
    let mut t = terminal(5, 3, 10);
    // The wide character does not fit in the last cell and goes to the next line.
    t.advance("abcd\u{65e5}e".as_bytes());
    assert_eq!(found(&t, "d\u{65e5}e"), [(0, 3, 1, 2)]);
}

#[test]
fn a_tab_is_searched_as_the_spaces_it_shows() {
    let mut t = terminal(20, 2, 10);
    t.advance(b"a\tb");
    assert_eq!(found(&t, "a       b"), [(0, 0, 0, 8)]);
}

#[test]
fn patterns_are_bounded() {
    assert!(LiteralPattern::new("").is_none());
    assert!(LiteralPattern::new(&"x".repeat(MAX_LITERAL_CHARS)).is_some());
    assert!(LiteralPattern::new(&"x".repeat(MAX_LITERAL_CHARS + 1)).is_none());
}

#[test]
fn debug_never_shows_the_pattern() {
    let scan = SearchScan::new(pattern("secret"));
    let text = format!("{scan:?}");
    assert!(!text.contains("secret") && !text.contains("['s'"));
    assert!(text.contains("chars: 6"), "{text}");
}

#[test]
fn a_long_history_takes_several_steps() {
    // 65,536 cells a step: 655 lines of 100 columns.
    let mut t = terminal(100, 10, 5_000);
    for i in 0..3_000 {
        t.advance(format!("row {i} end\r\n").as_bytes());
    }
    let (scan, steps) = scan(&t, "row 1");
    // 1, 10-19, 100-199 and 1000-1999.
    assert_eq!(scan.matches().len(), 1_111);
    assert_eq!(steps, 5);
    assert!(!scan.is_truncated());
    let lines: Vec<u32> = scan.matches().iter().map(|m| m.start.line).collect();
    assert!(lines.windows(2).all(|w| w[0] > w[1]), "newest first");
}

#[test]
fn steps_find_the_same_as_one_pass_over_a_line_longer_than_a_step() {
    // One wrapped line of 200,000 cells: every step starts and ends inside it.
    let mut t = terminal(100, 10, 5_000);
    let mut text = String::new();
    for i in 0..20_000 {
        write!(text, "a{i:08}z").unwrap();
    }
    t.advance(text.as_bytes());
    // Words that end or start a line, and some near the ends of the steps.
    for n in (10..20_000).step_by(655).chain((9..20_000).step_by(1_310)) {
        let word = format!("{:08}za{n:08}z", n - 1);
        let (scan, _) = scan(&t, &word);
        assert_eq!(scan.matches().len(), 1, "{word}");
        assert_eq!(scan.matches()[0].start.line, (n - 1) / 10);
    }
    let (scan, _) = scan(&t, "0000");
    let mut points: Vec<MatchPoint> = scan.matches().iter().map(|m| m.start).collect();
    let all = points.len();
    points.dedup();
    assert_eq!(points.len(), all, "no match is found twice");
}

#[test]
fn a_scan_stops_at_its_limit_with_the_newest_matches() {
    let mut t = terminal(100, 10, 5_000);
    t.advance("x".repeat(100 * 1_000).as_bytes());
    let (scan, _) = scan(&t, "x");
    assert!(scan.is_truncated() && scan.is_done());
    assert_eq!(scan.matches().len(), MAX_SEARCH_MATCHES);
    assert_eq!(cells(&scan.matches()[0]), (999, 99, 999, 99));
    assert_eq!(scan.into_matches().last().map(|m| m.start.line), Some(900));
}

#[test]
fn output_during_a_scan_moves_no_match() {
    let mut t = terminal(100, 10, 10_000);
    for i in 0..2_000 {
        t.advance(format!("row {i} end\r\n").as_bytes());
    }
    let mut scan = SearchScan::new(pattern("row 5 "));
    t.search_step(&mut scan);
    assert!(!scan.is_done());
    t.advance(&b"more\r\n".repeat(300));
    while !scan.is_done() {
        t.search_step(&mut scan);
    }
    assert_eq!(
        scan.matches().iter().map(cells).collect::<Vec<_>>(),
        [(5, 0, 5, 5)]
    );
}

#[test]
fn a_shrunk_history_ends_the_scan() {
    let mut t = terminal(100, 10, 10_000);
    t.advance(&b"text\r\n".repeat(2_000));
    let mut scan = SearchScan::new(pattern("text"));
    t.search_step(&mut scan);
    // Clears the history and the screen.
    t.advance(b"\x1b[3J\x1b[2J\x1b[H");
    while !scan.is_done() {
        t.search_step(&mut scan);
    }
}

#[test]
fn visible_matches_are_those_on_the_screen() {
    let mut t = terminal(10, 3, 100);
    for i in 0..10 {
        t.advance(format!("row {i}\r\n").as_bytes());
    }
    let shown = |t: &Terminal| -> Vec<u32> {
        t.visible_matches(&pattern("row"))
            .iter()
            .map(|m| m.start.line)
            .collect()
    };
    assert_eq!((t.first_visible_line(), shown(&t)), (8, vec![8, 9]));
    t.scroll(dolf_term::Scroll::Lines(5));
    assert_eq!((t.first_visible_line(), shown(&t)), (3, vec![3, 4, 5]));
    // One that begins above the screen and ends on it.
    let mut t = terminal(5, 2, 100);
    t.advance(b"\r\nabcdefgh\r\nx");
    assert_eq!(t.first_visible_line(), 2);
    let part = t.visible_matches(&pattern("defg"));
    assert_eq!(part.iter().map(cells).collect::<Vec<_>>(), [(1, 3, 2, 1)]);
}

#[test]
fn the_view_moves_only_to_a_match_off_the_screen() {
    let mut t = terminal(10, 11, 1_000);
    for i in 0..100 {
        t.advance(format!("row {i:02}\r\n").as_bytes());
    }
    let at = |t: &Terminal, text: &str| scan(t, text).0.matches()[0];
    let near = at(&t, "row 95");
    assert!(!t.show_match(near, 0));
    assert_eq!(t.display_offset(), 0);
    let far = at(&t, "row 40");
    assert!(t.show_match(far, 0));
    assert_eq!(t.first_visible_line(), 35, "in the middle");
    // Its row is covered (the search bar): the view moves to uncover it.
    let top = at(&t, "row 36");
    assert!(!t.show_match(top, 1));
    assert!(t.show_match(top, 2));
    assert_eq!(t.first_visible_line(), 31);
    // The oldest and the newest lines cannot go to the middle.
    let first = at(&t, "row 00");
    assert!(t.show_match(first, 2));
    assert_eq!(t.first_visible_line(), 0);
    assert!(!t.show_match(first, 2), "nowhere further to go");
    let last = at(&t, "row 99");
    assert!(t.show_match(last, 0));
    assert_eq!(t.display_offset(), 0);
}

#[test]
fn a_match_is_never_left_under_the_bar_of_a_short_pane() {
    let mut t = terminal(20, 5, 100);
    t.advance(b"needle\r\n");
    for i in 0..40 {
        t.advance(format!("row {i}\r\n").as_bytes());
    }
    t.advance(b"needle\r\n");
    for i in 0..40 {
        t.advance(format!("row {i}\r\n").as_bytes());
    }
    let (scan, _) = scan(&t, "needle");
    let newest = scan.matches()[0];
    for covered in 0..5 {
        t.scroll(Scroll::Bottom);
        assert!(t.show_match(newest, covered));
        let row = newest.start.line - t.first_visible_line();
        assert!((u32::from(covered)..5).contains(&row), "{covered}: {row}");
        assert!(!t.show_match(newest, covered), "it is already shown");
    }
}
