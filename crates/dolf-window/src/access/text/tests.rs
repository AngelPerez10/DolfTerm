use super::super::tree::AccessRect;
use super::document::{Document, Unit};
use super::*;

/// The rows of `rows`, numbered from `first`; one that ends in `>` goes on in the next. A
/// character past U+2E80 takes two columns.
pub(in crate::access) fn text(first: u64, rows: &[&str]) -> AccessText {
    let line = |(number, row): (u64, &&str)| {
        let wraps = row.ends_with('>');
        let row = row.trim_end_matches('>');
        let mut end = 0;
        let starts = row
            .char_indices()
            .map(|(byte, c)| {
                let col = end;
                end += 1 + u16::from(c >= '\u{2e80}');
                (byte, col)
            })
            .collect();
        AccessLine {
            number,
            text: row.to_owned(),
            starts,
            end,
            wraps,
        }
    };
    AccessText {
        lines: (first..).zip(rows).map(line).collect(),
        cursor: None,
        selection: Vec::new(),
        origin: (10.0, 20.0),
        cell: (8.0, 16.0),
        columns: 80,
        typed: 0,
        keys: 0,
        alternate: false,
        live: true,
    }
}

fn spot(line: u64, col: u16) -> AccessSpot {
    AccessSpot { line, col }
}

/// The units of `d` one after another, as a client reads them.
fn units(d: &Document<'_>, unit: Unit) -> Vec<String> {
    let mut range = d.enclosing(unit, 0);
    let mut all = vec![d.text(&range, usize::MAX)];
    loop {
        let (next, moved) = d.shift(unit, &range, 1);
        if moved == 0 {
            return all;
        }
        assert_eq!(next.start, range.end, "with nothing between them");
        all.push(d.text(&next, usize::MAX));
        range = next;
    }
}

#[test]
fn a_text_is_read_by_any_unit_from_the_start_to_the_end() {
    let t = text(7, &["git  log -1", "", "a long>", "er line", "end"]);
    let d = Document::new(&t);
    let whole = "git  log -1\r\n\r\na longer line\r\nend";
    assert_eq!(d.text(&(0..d.len()), usize::MAX), whole);
    let lines = ["git  log -1\r\n", "\r\n", "a long", "er line\r\n", "end"];
    assert_eq!(units(&d, Unit::Line), lines);
    let paragraphs = ["git  log -1\r\n", "\r\n", "a longer line\r\n", "end"];
    assert_eq!(units(&d, Unit::Paragraph), paragraphs);
    let words = [
        "git  ", "log ", "-", "1", "\r\n", "\r\n", "a ", "longer ", "line", "\r\n", "end",
    ];
    assert_eq!(units(&d, Unit::Word), words);
    assert_eq!(units(&d, Unit::Character).concat(), whole);
    assert_eq!(units(&d, Unit::Document), [whole]);
}

#[test]
fn a_text_with_nothing_has_no_units_to_go_to() {
    for rows in [&[][..], &[""]] {
        let t = text(0, rows);
        let d = Document::new(&t);
        for unit in [Unit::Character, Unit::Word, Unit::Line, Unit::Document] {
            assert_eq!(d.enclosing(unit, 0), 0..0);
            assert_eq!(d.step(unit, 0, 1), (0, 0));
            assert_eq!(d.step(unit, 0, -1), (0, 0));
            assert_eq!(d.shift(unit, &(0..0), 5), (0..0, 0));
        }
        assert_eq!(d.text(&(0..0), 9), "");
        assert_eq!(d.rects(&(0..0)), []);
        assert_eq!(d.at((50.0, 50.0)), 0);
        assert_eq!(d.find(&(0..0), "a", false, false), None);
        assert_eq!(d.place(d.spot(0)), 0);
    }
}

#[test]
fn every_place_is_found_again_by_its_spot() {
    let t = text(3, &["a\u{65e5}b", "", "wr>", "ap", "\u{65e5}"]);
    let d = Document::new(&t);
    for place in 0..=d.len() {
        assert_eq!(d.place(d.spot(place)), place, "{:?}", d.spot(place));
    }
    // The second column of a wide character is the character.
    assert_eq!(d.place(spot(3, 2)), 1);
    // Past the end of a row, its end; and out of the text, the nearest place.
    assert_eq!(d.place(spot(3, 60)), 3);
    assert_eq!(d.place(spot(0, 9)), 0);
    assert_eq!(d.place(spot(99, 0)), d.len());
}

#[test]
fn a_spot_stays_with_its_line_when_the_output_pushes_it() {
    let (before, after) = (
        text(0, &["one", "two", "three"]),
        text(1, &["two", "three", "4"]),
    );
    let spot = Document::new(&before).spot(4);
    let d = Document::new(&after);
    let at = d.place(spot);
    assert_eq!(d.text(&d.enclosing(Unit::Word, at), 99), "two");
}

#[test]
fn a_place_steps_over_as_many_units_as_there_are() {
    let t = text(0, &["one two", "three"]);
    let d = Document::new(&t);
    assert_eq!(d.step(Unit::Character, 0, 3), (3, 3));
    assert_eq!(d.step(Unit::Word, 1, 1), (4, 1));
    // From the middle of a word, its start is the first one back.
    assert_eq!(d.step(Unit::Word, 5, -1), (4, -1));
    assert_eq!(d.step(Unit::Word, 5, -9), (0, -2));
    assert_eq!(d.step(Unit::Line, 0, 9), (d.len(), 2));
    assert_eq!(d.step(Unit::Character, d.len(), 1), (d.len(), 0));
    assert_eq!(d.step(Unit::Line, 3, i32::MIN), (0, -1));
    assert_eq!(d.step(Unit::Line, 3, i32::MAX), (d.len(), 2));
}

#[test]
fn a_range_becomes_the_unit_it_moves_to() {
    let t = text(0, &["one two", "three"]);
    let d = Document::new(&t);
    assert_eq!(d.shift(Unit::Line, &(1..2), 1), (8..13, 1));
    assert_eq!(d.shift(Unit::Line, &(8..13), -5), (0..8, -1));
    // It stays as it is when there is nowhere to go.
    assert_eq!(d.shift(Unit::Line, &(9..10), 1), (9..10, 0));
    // An empty one is a place.
    assert_eq!(d.shift(Unit::Word, &(0..0), 1), (4..4, 1));
}

#[test]
fn no_more_text_is_given_than_was_asked() {
    let t = text(0, &["a\u{1f600}b", "c"]);
    let d = Document::new(&t);
    let all = 0..d.len();
    let given: Vec<String> = (0..8).map(|max| d.text(&all, max)).collect();
    let face = "\u{1f600}";
    // The face takes two units, and is not cut in half.
    let whole = format!("a{face}b\r\nc");
    let expected = [
        String::new(),
        "a".into(),
        "a".into(),
        format!("a{face}"),
        format!("a{face}b"),
        format!("a{face}b\r"),
        format!("a{face}b\r\n"),
        whole,
    ];
    assert_eq!(given, expected);
}

#[test]
fn a_text_is_looked_for_in_the_range_and_in_any_direction() {
    let t = text(0, &["Error: no", "an err>", "or again"]);
    let d = Document::new(&t);
    let all = 0..d.len();
    let found = |range, wanted, backward, any_case| {
        d.find(range, wanted, backward, any_case)
            .map(|r| d.text(&r, usize::MAX))
    };
    assert_eq!(d.find(&all, "error", false, true), Some(0..5));
    // Over the place where a long line was cut.
    assert_eq!(d.find(&all, "error", false, false), Some(13..18));
    assert_eq!(d.find(&all, "error", true, true), Some(13..18));
    assert_eq!(d.find(&(1..12), "error", false, true), None);
    assert_eq!(
        found(&all, "no\r\nan", false, false).as_deref(),
        Some("no\r\nan")
    );
    assert_eq!(found(&all, "", false, false), None);
    assert_eq!(found(&all, &"e".repeat(257), false, false), None);
}

#[test]
fn each_row_of_a_range_has_its_rectangle() {
    let t = text(5, &["ab\u{65e5}", "", "cd"]);
    let d = Document::new(&t);
    let rect = |x, y, w| AccessRect { x, y, w, h: 16.0 };
    let all = d.rects(&(1..d.len()));
    // From the second character; the empty row has none.
    assert_eq!(all, [rect(18.0, 20.0, 24.0), rect(10.0, 52.0, 16.0)]);
    assert_eq!(d.rects(&(1..1)), []);
    assert_eq!(d.rects(&(3..5)), [], "only line ends");
    // And from a point to the character that is there.
    assert_eq!(d.at((18.0, 20.0)), 1);
    assert_eq!(d.at((33.9, 35.9)), 2);
    assert_eq!(d.at((500.0, 20.0)), 3);
    assert_eq!(d.at((0.0, 0.0)), 0);
    assert_eq!(d.at((0.0, 900.0)), d.len());
}
