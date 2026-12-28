//! Tests of the search bar: where its parts go, what is under the pointer and what is drawn.

use super::*;
use crate::chrome::recorder::RecordingCanvas;
use crate::text_field::TextField;

fn pane(w: f32) -> RectF {
    RectF {
        x: 281.0,
        y: 44.0,
        w,
        h: 600.0,
    }
}

fn center(r: RectF) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn inside(inner: RectF, outer: RectF) -> bool {
    inner.x >= outer.x - 0.01
        && inner.y >= outer.y - 0.01
        && inner.x + inner.w <= outer.x + outer.w + 0.01
        && inner.y + inner.h <= outer.y + outer.h + 0.01
}

#[test]
fn the_bar_sits_at_the_top_right_of_its_pane() {
    let p = pane(900.0);
    let l = SearchBarLayout::compute(p);
    assert!((l.bar.x + l.bar.w - (p.x + p.w - 8.0)).abs() < 0.01);
    assert!((l.bar.y - (p.y + 8.0)).abs() < 0.01);
    for r in [l.field, l.count, l.next, l.previous, l.close] {
        assert!(inside(r, l.bar), "{r:?}");
    }
    // Left to right, without overlaps.
    let order = [l.field, l.count, l.next, l.previous, l.close];
    for pair in order.windows(2) {
        assert!(pair[0].x + pair[0].w <= pair[1].x + 0.01, "{pair:?}");
    }
}

#[test]
fn a_narrow_pane_drops_the_count_and_keeps_the_buttons() {
    for w in [0.0, 10.0, 60.0, 160.0, 250.0] {
        let p = pane(w);
        let l = SearchBarLayout::compute(p);
        for r in [l.bar, l.field, l.next, l.previous, l.close] {
            assert!(r.w >= 0.0 && r.w.is_finite(), "{w}: {r:?}");
        }
        if w >= 60.0 {
            assert!(inside(l.bar, p));
            assert!(inside(l.close, l.bar) && inside(l.next, l.bar));
        }
    }
    let l = SearchBarLayout::compute(pane(250.0));
    assert!(l.count.w == 0.0 && l.field.w >= 96.0);
}

#[test]
fn hits_every_part_and_swallows_the_rest() {
    let l = SearchBarLayout::compute(pane(900.0));
    for hit in [
        SearchHit::Field,
        SearchHit::Next,
        SearchHit::Previous,
        SearchHit::Close,
    ] {
        assert_eq!(l.hit(center(l.rect_of(hit))), Some(hit));
    }
    assert_eq!(l.hit(center(l.count)), Some(SearchHit::Bar));
    let y = l.bar.y + 10.0;
    assert_eq!(l.hit((l.bar.x + 1.0, y)), Some(SearchHit::Field));
    assert_eq!(l.hit((l.bar.x - 1.0, y)), None);
    assert_eq!(l.hit((l.bar.x + 10.0, l.bar.y + l.bar.h + 1.0)), None);
}

/// The bar with `text`, its Next button hovered.
fn drawn(text: &str, count: &str, found: bool) -> (SearchBarLayout, RecordingCanvas) {
    let l = SearchBarLayout::compute(pane(900.0));
    let mut field = TextField::single_line(256);
    field.insert(text);
    let mut c = RecordingCanvas::new(1.0);
    let view = SearchBarView {
        field: FieldView {
            field: &field,
            last: None,
            focused: true,
        },
        count,
        found,
        hover: Some(SearchHit::Next),
        pressed: None,
    };
    let _ = draw_search_bar(&mut c, &l, &view);
    (l, c)
}

#[test]
fn draws_the_text_and_the_count() {
    let (l, c) = drawn("cargo", "3 of 27", true);
    assert!(c.has_text("cargo") && c.has_text("3 of 27") && !c.has_text("Find"));
    assert!(c.fills().any(|(r, col)| r == l.next && col == SURFACE_3));
}

#[test]
fn the_arrows_are_off_without_matches() {
    let (l, c) = drawn("", "", false);
    assert!(c.has_text("Find"), "the placeholder");
    assert!(!c.fills().any(|(r, col)| r == l.next && col == SURFACE_3));
}
