//! Title, range, segmented control and the empty state.

use dolf_render::{Align, Canvas, TextStyle};

use super::clip::Clip;
use super::{lit, rect};
use crate::chrome::theme::{
    CARD_BG, CARD_STROKE, SURFACE_2, TEXT, USAGE_ACTIVE, USAGE_MUTED, USAGE_TRACK,
};
use crate::views::usage::layout::{UsageHit, UsageLayout, UsageSource, UsageViewState, visible};
use crate::views::usage::texts;

/// Title, range, segmented control and the esc chip.
pub(super) fn draw_header(c: &mut Clip<'_>, lay: &UsageLayout, st: &UsageViewState) {
    c.text(
        lay.title,
        texts::TITLE,
        TextStyle::KpiSmall,
        TEXT,
        Align::Start,
    );
    c.text(
        lay.subtitle,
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
                c.fill_round_rect(r, 5.0, USAGE_ACTIVE);
            } else if lit(st, UsageHit::Range(range)) {
                c.fill_round_rect(r, 5.0, SURFACE_2);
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
    // The layout leaves a second line for the longest explanation in a compact pane.
    let mut lines = [note, ""];
    if c.measure(note, TextStyle::Small) > r.w
        && let Some((at, _)) = note
            .match_indices(' ')
            .take_while(|(at, _)| *at < note.len() / 2)
            .last()
    {
        lines = [&note[..at], &note[at + 1..]];
    }
    let height = if lines[1].is_empty() { 42.0 } else { 60.0 };
    let y = r.y + (r.h - height).max(0.0) * 0.5;
    c.text(
        rect(r.x, y, r.w, 22.0),
        title,
        TextStyle::BodyMed,
        TEXT,
        Align::Center,
    );
    let mut top = y + 24.0;
    for line in lines.into_iter().filter(|s| !s.is_empty()) {
        c.text(
            rect(r.x, top, r.w, 18.0),
            line,
            TextStyle::Small,
            USAGE_MUTED,
            Align::Center,
        );
        top += 18.0;
    }
}
