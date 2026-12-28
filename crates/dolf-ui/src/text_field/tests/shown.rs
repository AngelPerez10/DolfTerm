//! Tests of what is on the screen: the pointer over the text, the IME's provisional text and
//! the drawing.

use dolf_render::{Color, RectF, TextStyle};

use super::super::{FieldLayout, FieldPaint};
use super::{NONE, RECT, SHIFT, area, compose, field, key, lay, press};
use crate::chrome::recorder::{Op, RecordingCanvas};
use crate::chrome::theme::{FIELD_SELECTION, TEXT, TEXT_SECONDARY};
use crate::text_field::keys::{VK_BACK, VK_END, VK_HOME, VK_LEFT};

pub(super) fn drawn(layout: &FieldLayout, focused: bool) -> RecordingCanvas {
    let mut c = RecordingCanvas::new(1.0);
    layout.draw(
        &mut c,
        &FieldPaint {
            placeholder: "Search",
            text: TEXT,
            focused,
        },
    );
    c
}

pub(super) fn texts(c: &RecordingCanvas) -> Vec<String> {
    c.ops
        .iter()
        .filter_map(|op| match op {
            Op::Text { s, .. } => Some(s.clone()),
            _ => None,
        })
        .collect()
}

// ---- The pointer ----------------------------------------------------------------------------

#[test]
fn a_click_puts_the_caret_at_the_nearest_gap() {
    let mut f = field("abcdef");
    let layout = lay(&f, None);
    f.on_down((100.0 + 7.0 * 2.0 + 3.0, 60.0), 1, false, &layout);
    assert_eq!(f.cursor(), 2);
    f.on_down((100.0 + 7.0 * 2.0 + 4.0, 60.0), 1, false, &layout);
    assert_eq!(f.cursor(), 3);
    f.on_down((-50.0, 60.0), 1, false, &layout);
    assert_eq!(f.cursor(), 0);
    f.on_down((900.0, 60.0), 1, true, &layout);
    assert_eq!(f.selected(), "abcdef", "Shift extends");
}

#[test]
fn a_drag_selects() {
    let mut f = field("abcdef");
    let layout = lay(&f, None);
    f.on_down((107.0, 60.0), 1, false, &layout);
    assert!(f.is_dragging());
    assert!(f.on_drag((121.0, 60.0), &layout));
    assert!(!f.on_drag((121.0, 60.0), &layout), "nothing moved");
    assert_eq!(f.selected(), "bc");
    f.end_drag();
    assert!(!f.on_drag((100.0, 60.0), &layout));
    assert_eq!(f.selected(), "bc");
}

#[test]
fn a_double_click_selects_the_word_and_a_triple_everything() {
    let mut f = field("one two");
    let layout = lay(&f, None);
    f.on_down((100.0 + 7.0 * 5.0, 60.0), 2, false, &layout);
    assert_eq!(f.selected(), "two");
    assert!(!f.on_drag((100.0, 60.0), &layout), "the word stays");
    f.on_down((102.0, 60.0), 2, false, &layout);
    assert_eq!(f.selected(), "one");
    f.on_down((900.0, 60.0), 2, false, &layout);
    assert_eq!(f.selected(), "two", "past the end: the last word");
    f.on_down((102.0, 60.0), 3, false, &layout);
    assert_eq!(f.selected(), "one two");
    let mut empty = field("");
    empty.on_down((102.0, 60.0), 2, false, &layout);
    assert_eq!(empty.selection(), None);
}

#[test]
fn a_click_finds_the_line_under_it() {
    let mut f = area("ab\ncd\nef");
    let layout = lay(&f, None);
    f.on_down((100.0, 50.0 + 18.0 + 5.0), 1, false, &layout);
    assert_eq!(f.cursor(), 3);
    f.on_down((100.0, 500.0), 1, false, &layout);
    assert_eq!(f.cursor(), 6, "below the last line");
}

// ---- The IME --------------------------------------------------------------------------------

#[test]
fn the_composition_is_shown_but_only_the_commit_enters() {
    let mut f = field("ab");
    press(&mut f, VK_LEFT, NONE);
    compose(&mut f, "\u{306b}\u{307b}", 1);
    assert_eq!(f.text(), "ab");
    let layout = lay(&f, None);
    let c = drawn(&layout, true);
    assert!(c.has_text("a\u{306b}\u{307b}b"), "{:?}", c.ops);
    // Underlined from its first character to its last.
    assert!(c.ops.iter().any(|op| matches!(
        op,
        Op::Line { from, to, .. } if (from.0, to.0) == (107.0, 121.0)
    )));
    // The caret inside it: after one of its characters.
    assert_eq!(layout.caret_rect().x, 114.0);
    f.set_composition(None);
    assert!(f.insert("\u{65e5}"));
    assert_eq!((f.text(), f.cursor()), ("a\u{65e5}b", 4));
}

#[test]
fn a_cancelled_composition_leaves_no_trace() {
    let mut f = field("ab");
    compose(&mut f, "xy", 2);
    compose(&mut f, "", 0);
    assert!(f.composition().is_none());
    assert_eq!(texts(&drawn(&lay(&f, None), true)), ["ab"]);
}

#[test]
fn a_composition_replaces_the_selection() {
    let mut f = field("abc");
    f.select_all();
    compose(&mut f, "x", 1);
    assert_eq!(f.text(), "");
}

#[test]
fn a_click_past_the_composition_lands_in_the_text() {
    let mut f = field("ab");
    f.on_key(&key(VK_HOME, NONE), None);
    compose(&mut f, "xyz", 3);
    let layout = lay(&f, None);
    assert_eq!(layout.index_at((100.0 + 7.0 * 4.0, 60.0)), 1);
    assert_eq!(layout.index_at((100.0 + 7.0 * 2.0, 60.0)), 0);
}

// ---- Drawing --------------------------------------------------------------------------------

#[test]
fn an_empty_field_shows_its_placeholder() {
    let c = drawn(&lay(&field(""), None), false);
    assert!(
        matches!(&c.ops[..], [Op::Text { s, c, .. }] if s == "Search" && *c == TEXT_SECONDARY),
        "{:?}",
        c.ops
    );
}

/// The rectangles filled with `color`.
fn fills(c: &RecordingCanvas, color: Color) -> Vec<RectF> {
    c.fills().filter(|f| f.1 == color).map(|f| f.0).collect()
}

#[test]
fn only_a_focused_field_shows_the_caret_and_the_selection() {
    let mut f = field("abcd");
    press(&mut f, VK_LEFT, SHIFT);
    press(&mut f, VK_LEFT, SHIFT);
    let layout = lay(&f, None);
    let c = drawn(&layout, true);
    let caret = fills(&c, TEXT);
    assert_eq!(caret.len(), 1);
    assert_eq!((caret[0].x, caret[0].w), (114.0, 1.0));
    let selection = fills(&c, FIELD_SELECTION);
    assert_eq!(selection.len(), 1);
    assert_eq!((selection[0].x, selection[0].w), (114.0, 14.0));
    let c = drawn(&layout, false);
    assert_eq!(c.fills().count(), 0);
}

#[test]
fn a_long_line_scrolls_by_characters_to_keep_the_caret_in_sight() {
    let mut f = field("0123456789abcdef");
    let end = lay(&f, None);
    assert_eq!(texts(&drawn(&end, true)), ["6789abcdef"]);
    assert_eq!(end.caret_rect().x, 170.0);
    // Moving inside what is shown does not scroll.
    for _ in 0..5 {
        f.on_key(&key(VK_LEFT, NONE), None);
    }
    let middle = lay(&f, Some(&end));
    assert_eq!(texts(&drawn(&middle, true)), ["6789abcdef"]);
    assert_eq!(middle.caret_rect().x, 135.0);
    f.on_key(&key(VK_HOME, NONE), None);
    let start = lay(&f, Some(&middle));
    assert_eq!(texts(&drawn(&start, true)), ["0123456789"]);
    // A click counts from what is shown.
    assert_eq!(end.index_at((100.0, 60.0)), 6);
    // Deleting at the end brings hidden text back instead of leaving a gap.
    f.on_key(&key(VK_END, NONE), None);
    f.on_key(&key(VK_BACK, NONE), None);
    f.on_key(&key(VK_BACK, NONE), None);
    assert_eq!(texts(&drawn(&lay(&f, Some(&end)), true)), ["456789abcd"]);
}

#[test]
fn nothing_is_drawn_outside_the_rectangle() {
    let right = RECT.x + RECT.w;
    for text in ["0123456789abcdef", "aaa bbb ccc ddd\neeeeeeeeeeeeeeeee fff"] {
        for mut f in [field(text), area(text)] {
            f.select_all();
            for op in drawn(&lay(&f, None), true).ops {
                let (x, end) = match op {
                    Op::FillRect { r, .. } => (r.x, r.x + r.w),
                    Op::Text { r, drawn, .. } => (r.x, r.x + drawn),
                    _ => continue,
                };
                assert!(x >= RECT.x && end <= right + 0.01, "{x}..{end}");
            }
        }
    }
}

#[test]
fn an_unchanged_text_keeps_its_lines() {
    // The stops are measured once per text, not once per frame.
    struct Counting(RecordingCanvas, usize);
    impl dolf_render::Canvas for Counting {
        fn fill_rect(&mut self, r: RectF, c: Color) {
            self.0.fill_rect(r, c);
        }
        fn fill_round_rect(&mut self, r: RectF, radius: f32, c: Color) {
            self.0.fill_round_rect(r, radius, c);
        }
        fn stroke_round_rect(&mut self, r: RectF, radius: f32, width: f32, c: Color) {
            self.0.stroke_round_rect(r, radius, width, c);
        }
        fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, c: Color) {
            self.0.line(from, to, width, c);
        }
        fn text(
            &mut self,
            r: RectF,
            s: &str,
            style: TextStyle,
            c: Color,
            align: dolf_render::Align,
        ) -> f32 {
            self.0.text(r, s, style, c, align)
        }
        fn measure(&mut self, s: &str, style: TextStyle) -> f32 {
            self.0.measure(s, style)
        }
        fn text_stops(&mut self, s: &str, style: TextStyle) -> Vec<f32> {
            self.1 += 1;
            self.0.text_stops(s, style)
        }
        fn logo(&mut self, id: dolf_render::LogoId, r: RectF) {
            self.0.logo(id, r);
        }
        fn scale(&self) -> f32 {
            self.0.scale()
        }
    }
    let mut c = Counting(RecordingCanvas::new(1.0), 0);
    let mut f = area("aaa bbb ccc");
    let first = FieldLayout::compute(&mut c, &f, RECT, TextStyle::Body, None);
    assert_eq!(c.1, 1);
    f.on_key(&key(VK_LEFT, NONE), Some(&first));
    let second = FieldLayout::compute(&mut c, &f, RECT, TextStyle::Body, Some(&first));
    assert_eq!(c.1, 1, "the caret moved, the text did not change");
    f.insert("x");
    let _ = FieldLayout::compute(&mut c, &f, RECT, TextStyle::Body, Some(&second));
    assert_eq!(c.1, 2);
}
