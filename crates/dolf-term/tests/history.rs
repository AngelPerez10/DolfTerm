use dolf_term::{
    GridPoint, GridSize, Scroll, SearchDirection, SearchError, SelectionKind, Terminal,
    TerminalConfig, TextRange,
};

fn filled(scrollback: u32) -> Terminal {
    let mut t = Terminal::new(
        GridSize::new(20, 10),
        &TerminalConfig {
            scrollback_lines: scrollback,
            ..Default::default()
        },
    );
    let body: Vec<String> = (0..30).map(|i| format!("line{i}")).collect();
    t.advance(body.join("\r\n").as_bytes());
    t
}

fn pt(line: i32, col: u16) -> GridPoint {
    GridPoint { line, col }
}

#[test]
fn history_grows_with_output() {
    assert_eq!(filled(100).scrollback_len(), 20);
}
#[test]
fn history_is_capped() {
    assert_eq!(filled(5).scrollback_len(), 5);
}
#[test]
fn zero_scrollback_keeps_no_history() {
    assert_eq!(filled(0).scrollback_len(), 0);
}
#[test]
fn scrollback_request_is_capped_at_the_library_limit() {
    let mut t = Terminal::new(
        GridSize::new(10, 2),
        &TerminalConfig {
            scrollback_lines: u32::MAX,
            ..Default::default()
        },
    );
    let limit = dolf_term::MAX_SCROLLBACK_LINES as usize;
    t.advance(&b"x\r\n".repeat(limit + 1_000));
    assert_eq!(t.scrollback_len(), limit);
}
#[test]
fn scrolling_moves_the_view() {
    let mut t = filled(100);
    t.scroll(Scroll::Lines(3));
    assert_eq!(t.display_offset(), 3);
    assert!(t.screen_text().starts_with("line17\n"));
    assert!(t.screen_text().ends_with("line26"));
    t.scroll(Scroll::Top);
    assert_eq!(t.display_offset(), 20);
    t.scroll(Scroll::Bottom);
    assert_eq!(t.display_offset(), 0);
}
#[test]
fn page_scrolling_moves_by_a_screen() {
    let mut t = filled(100);
    t.scroll(Scroll::PageUp);
    assert_eq!(t.display_offset(), 10);
    t.scroll(Scroll::PageDown);
    assert_eq!(t.display_offset(), 0);
    t.scroll(Scroll::Lines(-5));
    assert_eq!(t.display_offset(), 0);
}
#[test]
fn backward_search_finds_nearest_match_in_history() {
    let mut t = filled(100);
    let r = t
        .search(r"line1\d", pt(9, 19), SearchDirection::Backward)
        .unwrap()
        .unwrap();
    assert_eq!(t.text_in_range(r), "line19");
    assert!(r.start.line < 0);
}
#[test]
fn search_without_match_returns_none() {
    let mut t = filled(100);
    assert_eq!(
        t.search("absent", pt(0, 0), SearchDirection::Forward)
            .unwrap(),
        None
    );
}
#[test]
fn search_rejects_bad_patterns() {
    let mut t = filled(10);
    assert_eq!(
        t.search(&"a".repeat(1_025), pt(0, 0), SearchDirection::Forward),
        Err(SearchError::PatternTooLong)
    );
    assert!(matches!(
        t.search("(", pt(0, 0), SearchDirection::Forward),
        Err(SearchError::InvalidPattern(_))
    ));
}
#[test]
fn invalid_pattern_message_does_not_echo_the_pattern() {
    let mut t = filled(10);
    let Err(SearchError::InvalidPattern(msg)) =
        t.search("(secret", pt(0, 0), SearchDirection::Forward)
    else {
        panic!("expected InvalidPattern");
    };
    assert!(!msg.contains("secret"), "{msg}");
}
#[test]
fn pattern_at_the_limit_is_accepted() {
    let mut t = filled(10);
    assert!(
        t.search(&"a".repeat(1_024), pt(0, 0), SearchDirection::Forward)
            .is_ok()
    );
}
#[test]
fn out_of_range_origins_are_clamped() {
    let mut t = filled(100);
    let r = t
        .search("line0", pt(i32::MIN, 0), SearchDirection::Forward)
        .unwrap()
        .unwrap();
    assert_eq!(t.text_in_range(r), "line0");
    let r = t
        .search("line29", pt(i32::MAX, u16::MAX), SearchDirection::Backward)
        .unwrap()
        .unwrap();
    assert_eq!(t.text_in_range(r), "line29");
}
#[test]
fn search_spans_the_full_history() {
    let mut t = filled(100);
    let r = t
        .search("line0", pt(9, 0), SearchDirection::Backward)
        .unwrap()
        .unwrap();
    assert_eq!(r.start.line, -20);
}
#[test]
fn simple_and_line_selection_text() {
    let mut t = filled(100);
    t.set_selection(
        Some(TextRange {
            start: pt(0, 0),
            end: pt(0, 4),
        }),
        SelectionKind::Simple,
    );
    assert_eq!(t.selection_text().as_deref(), Some("line2"));
    t.set_selection(
        Some(TextRange {
            start: pt(0, 2),
            end: pt(1, 2),
        }),
        SelectionKind::Line,
    );
    assert_eq!(t.selection_text().as_deref(), Some("line20\nline21"));
    t.set_selection(None, SelectionKind::Simple);
    assert_eq!(t.selection_text(), None);
}
#[test]
fn block_selection_takes_a_rectangle() {
    let mut t = filled(100);
    t.set_selection(
        Some(TextRange {
            start: pt(0, 1),
            end: pt(1, 3),
        }),
        SelectionKind::Block,
    );
    assert_eq!(t.selection_text().as_deref(), Some("ine\nine"));
}
#[test]
fn selection_in_history_is_readable() {
    let mut t = filled(100);
    t.set_selection(
        Some(TextRange {
            start: pt(-20, 0),
            end: pt(-20, 4),
        }),
        SelectionKind::Simple,
    );
    assert_eq!(t.selection_text().as_deref(), Some("line0"));
}
#[test]
fn tabs_copy_as_a_tab_but_render_as_spaces() {
    let mut t = Terminal::new(GridSize::new(20, 5), &TerminalConfig::default());
    t.advance(b"a\tb");
    let r = TextRange {
        start: pt(0, 0),
        end: pt(0, 19),
    };
    assert_eq!(t.text_in_range(r), "a\tb");
    assert_eq!(t.screen_text(), format!("a{}b", " ".repeat(7)));
}

#[test]
fn extreme_scroll_deltas_saturate() {
    let mut t = filled(100);
    t.scroll(Scroll::Lines(3));
    t.scroll(Scroll::Lines(i32::MAX));
    assert_eq!(t.display_offset(), t.scrollback_len());
    t.scroll(Scroll::Lines(i32::MIN));
    assert_eq!(t.display_offset(), 0);
}
#[test]
fn evicted_selection_never_panics() {
    let mut t = filled(5);
    t.set_selection(
        Some(TextRange {
            start: pt(-5, 0),
            end: pt(-5, 4),
        }),
        SelectionKind::Simple,
    );
    let more: Vec<String> = (0..40).map(|i| format!("more{i}")).collect();
    t.advance(format!("\r\n{}", more.join("\r\n")).as_bytes());
    let text = t.selection_text();
    assert!(
        text.as_ref().is_none_or(|s| !s.contains("line")),
        "{text:?}"
    );
}

#[test]
fn initial_clear_preserves_the_first_history_row_and_its_number() {
    let mut t = Terminal::new(GridSize::new(32, 4), &TerminalConfig::default());
    t.advance(b"first\x1b[2");
    t.advance(b"J\x1b[Hprompt");
    assert_eq!(t.scrollback_len(), 1);
    assert_eq!(t.screen_text(), "prompt");
    t.scroll(Scroll::Top);
    assert_eq!(t.first_visible_line(), 0);
    assert_eq!(t.screen_text(), "first\nprompt");
    t.scroll(Scroll::Bottom);
    t.advance(b"\r\nsecond\r\nthird\r\nfourth\r\nfifth");
    assert_eq!(t.scrollback_len(), 2);
    t.scroll(Scroll::Top);
    assert_eq!(t.first_visible_line(), 0);
    assert_eq!(t.screen_text(), "first\nprompt\nsecond\nthird");
}

#[test]
fn startup_clear_allows_regrowth_across_the_row_cache_boundary() {
    let mut t = Terminal::new(
        GridSize::new(32, 4),
        &TerminalConfig {
            scrollback_lines: 1_004,
            ..TerminalConfig::default()
        },
    );
    t.advance(b"previous\x1b[2J\x1b[H");
    for n in 0..1_010 {
        t.advance(format!("row {n}\r\n").as_bytes());
    }
    assert_eq!(t.scrollback_len(), 1_004);
    assert_eq!(t.screen_text(), "row 1007\nrow 1008\nrow 1009");
    t.scroll(Scroll::Top);
    assert_eq!(t.first_visible_line(), 4);
    assert_eq!(t.screen_text(), "row 3\nrow 4\nrow 5\nrow 6");
    t.scroll(Scroll::Bottom);
    t.advance(b"\x1b[3J");
    assert_eq!(t.scrollback_len(), 0);
    assert_eq!(t.screen_text(), "row 1007\nrow 1008\nrow 1009");
}
