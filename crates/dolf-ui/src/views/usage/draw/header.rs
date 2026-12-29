//! Title, range, segmented control and the empty state.

use dolf_render::{Align, Canvas, RectF, TextStyle};

use super::clip::Clip;
use super::{lit, rect};
use crate::chrome::theme::{
    CARD_BG, CARD_STROKE, INPUT_BAR, SURFACE_2, TEXT, USAGE_ACTIVE, USAGE_MUTED, USAGE_TRACK,
};
use crate::views::usage::layout::{UsageHit, UsageLayout, UsageSource, UsageViewState, visible};
use crate::views::usage::texts;

/// Title, range, segmented control and the esc chip.
pub(super) fn draw_header(c: &mut Clip<'_>, lay: &UsageLayout, st: &UsageViewState) {
    let title = lay.title;
    let icon = title.w >= 168.0;
    let indent = if icon { 31.0 } else { 0.0 };
    if icon && visible(lay.pane, title) {
        let x = title.x + 3.0;
        let y = title.y + 20.0;
        for (offset, height) in [(2.0, 7.0), (9.0, 14.0), (16.0, 10.0)] {
            c.line(
                (x + offset, y - 4.0),
                (x + offset, y - height),
                2.0,
                INPUT_BAR,
            );
        }
        c.line((x, y), (x + 18.0, y), 1.5, INPUT_BAR);
    }
    let inset = |r: RectF| rect(r.x + indent, r.y, (r.w - indent).max(0.0), r.h);
    c.text(
        inset(title),
        texts::TITLE,
        TextStyle::KpiSmall,
        TEXT,
        Align::Start,
    );
    c.text(
        inset(lay.subtitle),
        &texts::subtitle(st),
        TextStyle::Small,
        USAGE_MUTED,
        Align::Start,
    );
    if visible(lay.pane, lay.segmented) {
        c.fill_round_rect(lay.segmented, 8.0, CARD_BG);
        c.stroke_round_rect(lay.segmented, 8.0, 1.0, CARD_STROKE);
        for &(range, r) in &lay.segments {
            let active = range == st.range;
            if active {
                c.fill_round_rect(r, 6.0, USAGE_ACTIVE);
            } else if lit(st, UsageHit::Range(range)) {
                c.fill_round_rect(r, 6.0, SURFACE_2);
            }
            let color = if active { TEXT } else { USAGE_MUTED };
            c.text(
                r,
                texts::segment(range),
                TextStyle::Body,
                color,
                Align::Center,
            );
        }
    }
    if visible(lay.pane, lay.esc) {
        if lit(st, UsageHit::Esc) {
            c.fill_round_rect(lay.esc, 4.0, SURFACE_2);
        }
        c.stroke_round_rect(lay.esc, 4.0, 1.0, USAGE_TRACK);
        c.text(lay.esc, "esc", TextStyle::Tiny, USAGE_MUTED, Align::Center);
    }
}

pub(super) fn draw_empty_note(c: &mut Clip<'_>, lay: &UsageLayout, source: &UsageSource) {
    let r = lay.empty_note;
    if !visible(lay.pane, r) {
        return;
    }
    let (title, note) = texts::empty_note(source);
    c.text(
        rect(r.x, r.y, r.w, 22.0),
        title,
        TextStyle::BodyMed,
        TEXT,
        Align::Center,
    );
    c.text(
        rect(r.x, r.y + 24.0, r.w, 18.0),
        note,
        TextStyle::Small,
        USAGE_MUTED,
        Align::Center,
    );
}
