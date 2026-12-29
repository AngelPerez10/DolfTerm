use super::*;
use crate::history::{GridPoint, Scroll, SelectionKind, TextRange};
use crate::terminal::{GridSize, TerminalConfig};

fn terminal(cols: u16, rows: u16, output: &str) -> Terminal {
    let mut t = Terminal::new(GridSize::new(cols, rows), &TerminalConfig::default());
    t.advance(output.as_bytes());
    t
}

fn texts(page: &Page) -> Vec<&str> {
    page.lines.iter().map(|l| l.text.as_str()).collect()
}

fn at(line: u64, col: u16) -> MatchPoint {
    MatchPoint { line, col }
}

#[test]
fn an_empty_screen_is_a_blank_under_the_cursor() {
    let page = terminal(10, 4, "").page();
    assert_eq!(texts(&page), [" "]);
    assert_eq!(page.cursor, Some(at(0, 0)));
    // Without the cursor, a line with nothing.
    let page = terminal(10, 4, "\x1b[?25l").page();
    assert_eq!(texts(&page), [""]);
    assert_eq!(page.cursor, None);
}

#[test]
fn the_blanks_at_the_end_go_but_for_the_ones_before_the_cursor() {
    let page = terminal(20, 6, "one   \r\n\r\nC:\\> ").page();
    // The blank after the prompt, and the one under the cursor.
    assert_eq!(texts(&page), ["one", "", "C:\\>  "]);
    assert_eq!(page.cursor, Some(at(2, 5)));
    assert_eq!(page.lines[0].end, 3);
    assert_eq!(page.lines[2].end, 6);
    assert!(page.live && !page.alternate);
}

#[test]
fn a_wide_character_is_one_and_takes_two_columns() {
    let page = terminal(10, 2, "\u{65e5}a e\u{301}\x1b[?25l").page();
    let line = &page.lines[0];
    assert_eq!(line.text, "\u{65e5}a e\u{301}");
    assert_eq!(line.starts, [(0, 0), (3, 2), (4, 3), (5, 4)]);
    assert_eq!(line.end, 5);
}

#[test]
fn a_line_that_fills_its_row_goes_on_in_the_next() {
    let page = terminal(4, 4, "abcdef\r\nabcd\r\nx\x1b[?25l").page();
    assert_eq!(texts(&page), ["abcd", "ef", "abcd", "x"]);
    let wraps: Vec<bool> = page.lines.iter().map(|l| l.wraps).collect();
    assert_eq!(wraps, [true, false, false, false]);
    // The blanks where it is cut are of the text.
    let page = terminal(4, 4, "ab  cd\x1b[?25l").page();
    assert_eq!(texts(&page), ["ab  ", "cd"]);
}

#[test]
fn what_is_hidden_reads_as_blanks() {
    let page = terminal(20, 2, "a\x1b[8msecret\x1b[0mb\tc\x1b[?25l").page();
    assert_eq!(texts(&page), ["a      b        c"]);
    assert!(!format!("{page:?}").contains("a  "));
}

#[test]
fn a_line_keeps_its_number_while_the_output_pushes_it() {
    let mut t = terminal(10, 3, "one\r\ntwo\r\nthree");
    let number = |t: &Terminal, text: &str| {
        let page = t.page();
        page.lines
            .iter()
            .find(|l| l.text.trim_end() == text)
            .map(|l| l.number)
    };
    let three = number(&t, "three");
    assert_eq!(three, Some(2));
    t.advance(b"\r\nfour\r\nfive");
    assert_eq!(number(&t, "three"), three);
    assert_eq!(number(&t, "one"), None);
    // The history, without the cursor, which is further down.
    t.scroll(Scroll::Top);
    let page = t.page();
    assert_eq!(texts(&page), ["one", "two", "three"]);
    assert_eq!((page.live, page.cursor), (false, None));
    // The cursor is still in view if the view goes up by less than what is under it.
    let mut t = terminal(10, 3, "1\r\n2\r\n3\r\n4\x1b[1;1H");
    t.scroll(Scroll::Lines(1));
    assert_eq!(t.page().cursor, Some(at(1, 0)));
}

#[test]
fn the_selection_is_told_as_far_as_it_is_in_view() {
    let mut t = terminal(10, 3, "one\r\ntwo\r\nthree\r\nfour");
    assert_eq!(t.page().selection, []);
    let mut select = |from: (i32, u16), to: (i32, u16)| {
        let point = |(line, col)| GridPoint { line, col };
        let range = TextRange {
            start: point(from),
            end: point(to),
        };
        t.set_selection(Some(range), SelectionKind::Simple);
        t.page().selection
    };
    assert_eq!(select((0, 1), (1, 2)), [(at(1, 1), at(2, 3))]);
    // From the line that went to the history.
    assert_eq!(select((-1, 1), (0, 1)), [(at(1, 0), at(1, 2))]);
    assert_eq!(select((-1, 0), (-1, 2)), []);
}

#[test]
fn a_block_is_told_row_by_row() {
    let mut t = terminal(10, 3, "one\r\ntwo\r\nthree\r\nfour");
    let mut select = |from: (i32, u16), to: (i32, u16)| {
        let point = |(line, col)| GridPoint { line, col };
        let range = TextRange {
            start: point(from),
            end: point(to),
        };
        t.set_selection(Some(range), SelectionKind::Block);
        t.page().selection
    };
    let rows = [(at(1, 1), at(1, 3)), (at(2, 1), at(2, 3))];
    assert_eq!(select((0, 1), (1, 2)), rows);
    // Only the rows in view, and the same columns in the first one.
    assert_eq!(select((-1, 1), (1, 2)), rows);
}

#[test]
fn a_full_screen_program_is_told() {
    let mut t = terminal(10, 3, "shell\x1b[?1049h\x1b[Hvim");
    assert!(t.page().alternate);
    assert_eq!(texts(&t.page()), ["vim "]);
    t.advance(b"\x1b[?1049l");
    assert!(!t.page().alternate);
    assert_eq!(texts(&t.page()), ["shell "]);
}
