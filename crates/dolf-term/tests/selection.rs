use dolf_term::{
    CellFlags, GridPoint, GridSize, RenderFrame, Scroll, SelectionKind, Side, Terminal,
    TerminalConfig,
};

fn term(cols: u16, rows: u16, text: &str) -> Terminal {
    let mut t = Terminal::new(GridSize::new(cols, rows), &TerminalConfig::default());
    t.advance(text.as_bytes());
    t
}

fn pt(line: i32, col: u16) -> GridPoint {
    GridPoint { line, col }
}

fn frame(t: &Terminal) -> RenderFrame {
    let mut f = RenderFrame::default();
    t.render_into(&mut f);
    f
}

#[test]
fn drag_selects_from_anchor_to_point() {
    let mut t = term(80, 24, "hello world");
    t.start_selection(pt(0, 0), Side::Left, SelectionKind::Simple);
    t.update_selection(pt(0, 4), Side::Right);
    assert!(t.has_selection());
    assert_eq!(t.selection_text().as_deref(), Some("hello"));
}

#[test]
fn click_without_crossing_half_a_cell_selects_nothing() {
    let mut t = term(80, 24, "hello world");
    t.start_selection(pt(0, 3), Side::Left, SelectionKind::Simple);
    t.update_selection(pt(0, 3), Side::Left);
    assert!(!t.has_selection());
    assert_eq!(t.selection_text(), None);
}

#[test]
fn word_selection_expands_to_the_word() {
    let mut t = term(80, 24, "foo bar-baz qux");
    t.start_selection(pt(0, 6), Side::Left, SelectionKind::Word);
    t.update_selection(pt(0, 6), Side::Left);
    assert_eq!(t.selection_text().as_deref(), Some("bar-baz"));
}

#[test]
fn line_selection_copies_the_line_without_newline() {
    let mut t = term(80, 24, "first\r\nsecond");
    t.start_selection(pt(1, 2), Side::Left, SelectionKind::Line);
    t.update_selection(pt(1, 2), Side::Left);
    assert_eq!(t.selection_text().as_deref(), Some("second"));
}

#[test]
fn block_selection_copies_a_rectangle() {
    let mut t = term(80, 24, "abcd\r\nefgh");
    t.start_selection(pt(0, 1), Side::Left, SelectionKind::Block);
    t.update_selection(pt(1, 2), Side::Right);
    assert_eq!(t.selection_text().as_deref(), Some("bc\nfg"));
}

#[test]
fn copied_lines_carry_no_trailing_blanks() {
    let mut t = term(80, 24, "ab   \r\ncd");
    t.start_selection(pt(0, 0), Side::Left, SelectionKind::Simple);
    t.update_selection(pt(1, 79), Side::Right);
    assert_eq!(t.selection_text().as_deref(), Some("ab\ncd"));
}

#[test]
fn selection_follows_content_into_history() {
    let mut t = term(80, 24, "MARK");
    t.start_selection(pt(0, 0), Side::Left, SelectionKind::Simple);
    t.update_selection(pt(0, 3), Side::Right);
    let flood: String = (0..30).map(|_| "\r\n").collect();
    t.advance(flood.as_bytes());
    assert_eq!(t.selection_text().as_deref(), Some("MARK"));
}

#[test]
fn viewport_point_accounts_for_scrollback_offset() {
    let body: Vec<String> = (0..50).map(|i| format!("line{i}")).collect();
    let mut t = term(80, 24, &body.join("\r\n"));
    assert_eq!(t.viewport_point(0, 0).line, 0);
    t.scroll(Scroll::Lines(10));
    assert_eq!(t.viewport_point(0, 0).line, -10);
    assert_eq!(t.viewport_point(5, 7), pt(-5, 7));
    // Out-of-screen coordinates are clamped.
    assert_eq!(t.viewport_point(500, 500), pt(23 - 10, 79));
}

#[test]
fn wide_char_is_copied_once() {
    let mut t = term(80, 24, "a漢b");
    t.start_selection(pt(0, 2), Side::Left, SelectionKind::Simple);
    t.update_selection(pt(0, 2), Side::Right);
    assert_eq!(t.selection_text().as_deref(), Some("漢"));
}

#[test]
fn render_marks_selected_cells_only() {
    let mut t = term(80, 24, "hello");
    let before = frame(&t);
    t.start_selection(pt(0, 1), Side::Left, SelectionKind::Simple);
    t.update_selection(pt(0, 3), Side::Right);
    let after = frame(&t);
    let row = after.row(0);
    for (i, c) in row.iter().enumerate() {
        assert_eq!(
            c.flags.contains(CellFlags::SELECTED),
            (1..=3).contains(&i),
            "cell {i}"
        );
        assert_eq!(c.fg, before.row(0)[i].fg);
        assert_eq!(c.bg, before.row(0)[i].bg);
    }
    assert!(
        after
            .row(1)
            .iter()
            .all(|c| !c.flags.contains(CellFlags::SELECTED)),
        "other rows stay unmarked"
    );
}

#[test]
fn render_marks_selection_at_the_scrolled_position() {
    let body: Vec<String> = (0..50).map(|i| format!("line{i}")).collect();
    let mut t = term(80, 24, &body.join("\r\n"));
    // History line -10 is on screen after scrolling up by 10 at visible row 0.
    t.scroll(Scroll::Lines(10));
    let p = t.viewport_point(0, 0);
    t.start_selection(p, Side::Left, SelectionKind::Line);
    t.update_selection(p, Side::Left);
    let f = frame(&t);
    assert!(
        f.row(0)
            .iter()
            .all(|c| c.flags.contains(CellFlags::SELECTED))
    );
    assert!(
        f.row(1)
            .iter()
            .all(|c| !c.flags.contains(CellFlags::SELECTED))
    );
    t.scroll(Scroll::Bottom);
    let f = frame(&t);
    assert!(
        f.cells
            .iter()
            .all(|c| !c.flags.contains(CellFlags::SELECTED))
    );
}

#[test]
fn clear_selection_removes_it() {
    let mut t = term(80, 24, "hello");
    t.start_selection(pt(0, 0), Side::Left, SelectionKind::Simple);
    t.update_selection(pt(0, 3), Side::Right);
    assert!(t.has_selection());
    t.clear_selection();
    assert!(!t.has_selection());
    assert!(
        frame(&t)
            .cells
            .iter()
            .all(|c| !c.flags.contains(CellFlags::SELECTED))
    );
}

fn selected_cols(t: &Terminal, n: usize) -> Vec<bool> {
    frame(t).row(0)[..n]
        .iter()
        .map(|c| c.flags.contains(CellFlags::SELECTED))
        .collect()
}

#[test]
fn selecting_the_spacer_marks_the_wide_cell() {
    let mut t = term(80, 24, "a漢b");
    t.start_selection(pt(0, 2), Side::Left, SelectionKind::Simple);
    t.update_selection(pt(0, 2), Side::Right);
    assert_eq!(selected_cols(&t, 4), [false, true, true, false]);
}

#[test]
fn selecting_the_wide_cell_marks_its_spacer() {
    let mut t = term(80, 24, "a漢b");
    t.start_selection(pt(0, 1), Side::Left, SelectionKind::Simple);
    t.update_selection(pt(0, 1), Side::Right);
    assert_eq!(selected_cols(&t, 4), [false, true, true, false]);
}

/// From the right half of the last column to its left half in another row: no column is whole.
#[test]
fn a_block_past_the_last_column_selects_nothing() {
    for cols in [2, 20] {
        let mut t = Terminal::new(GridSize::new(cols, 5), &TerminalConfig::default());
        t.advance(b"\x1b[1;1Hab\x1b[2;1Hcd");
        let last = cols - 1;
        for (from, to) in [
            ((1, Side::Left), (0, Side::Right)),
            ((0, Side::Right), (1, Side::Left)),
        ] {
            t.start_selection(t.viewport_point(from.0, last), from.1, SelectionKind::Block);
            t.update_selection(t.viewport_point(to.0, last), to.1);
            assert_eq!(t.selection_text(), None);
            assert!(!t.has_selection());
        }
    }
}
