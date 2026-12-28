//! Agent usage drawing and layout, on the recording canvas.

mod blocks;
mod headline;
mod layout;

use dolf_render::{Color, RectF};

use super::draw::draw_all;
use super::{Range, UsageData, UsageLayout, UsageSource, UsageSummary, UsageViewState};
use crate::chrome::recorder::{Op, RecordingCanvas};

const WIDE: RectF = RectF {
    x: 281.0,
    y: 44.0,
    w: 1280.0,
    h: 1400.0,
};

const NARROW: RectF = RectF {
    x: 281.0,
    y: 44.0,
    w: 359.0,
    h: 700.0,
};

fn state(range: Range) -> UsageViewState {
    UsageViewState {
        range,
        agent: None,
        hover: None,
        pressed: None,
        scroll: 0.0,
        empty: false,
        source: UsageSource::Read("14:05".to_owned()),
    }
}

fn record(pane: RectF, s: &UsageSummary, d: &UsageData, st: &UsageViewState) -> RecordingCanvas {
    draw_checked(&UsageLayout::compute(pane, s, st), s, d, st)
}

/// Draws and requires that nothing was dropped as misplaced: only what crosses the top or
/// bottom edge (scroll) may be left out.
fn draw_checked(
    l: &UsageLayout,
    s: &UsageSummary,
    d: &UsageData,
    st: &UsageViewState,
) -> RecordingCanvas {
    let mut c = RecordingCanvas::new(1.0);
    let misplaced = draw_all(&mut c, l, s, d, st);
    assert_eq!(misplaced, 0, "misplaced in {:?}", l.pane);
    c
}

fn rect_inside(r: RectF, pane: RectF) -> bool {
    [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite())
        && r.w >= 0.0
        && r.h >= 0.0
        && r.x >= pane.x
        && r.y >= pane.y
        && r.x + r.w <= pane.x + pane.w + 0.001
        && r.y + r.h <= pane.y + pane.h + 0.001
}

fn point_inside(p: (f32, f32), pane: RectF) -> bool {
    rect_inside(
        RectF {
            x: p.0,
            y: p.1,
            w: 0.0,
            h: 0.0,
        },
        pane,
    )
}

/// Every op lies inside `pane`, with finite coordinates.
fn assert_all_inside(c: &RecordingCanvas, pane: RectF) {
    for op in &c.ops {
        let ok = match op {
            Op::FillRect { r, .. }
            | Op::FillRoundRect { r, .. }
            | Op::StrokeRoundRect { r, .. }
            | Op::Logo { r, .. } => rect_inside(*r, pane),
            Op::Text { r, drawn, .. } => rect_inside(*r, pane) && drawn.is_finite(),
            Op::Line {
                from, to, width, ..
            } => point_inside(*from, pane) && point_inside(*to, pane) && width.is_finite(),
        };
        assert!(ok, "{op:?} outside {pane:?}");
    }
}

fn centre(r: RectF) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn text_color(c: &RecordingCanvas, s: &str) -> Option<Color> {
    c.texts_of(s).find_map(|op| match op {
        Op::Text { c, .. } => Some(*c),
        _ => None,
    })
}
