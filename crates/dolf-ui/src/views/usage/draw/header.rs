//! Title, range, segmented control and the empty state.

use dolf_render::{Align, Canvas, TextStyle};

use super::clip::Clip;
use super::{lit, rect};
use crate::chrome::theme::{
    CHIP_BORDER, SEARCH_BORDER, SURFACE_1, SURFACE_2, SURFACE_3, TEXT, TEXT_SECONDARY,
};
use crate::views::usage::layout::{UsageHit, UsageLayout, UsageSource, UsageViewState, visible};
use crate::views::usage::model::Range;

fn range_label(r: Range) -> &'static str {
    match r {
        Range::Days7 => "Last 7 days",
        Range::Days30 => "Last 30 days",
        Range::Days90 => "Last 90 days",
        Range::All => "All time",
    }
}

fn segment_label(r: Range) -> &'static str {
    match r {
        Range::Days7 => "7 days",
        Range::Days30 => "30 days",
        Range::Days90 => "90 days",
        Range::All => "All",
    }
}

/// Title, range, segmented control and the esc chip.
pub(super) fn draw_header(c: &mut Clip<'_>, lay: &UsageLayout, st: &UsageViewState) {
    c.text(
        lay.title,
        "Agent usage",
        TextStyle::Title,
        TEXT,
        Align::Start,
    );
    let subtitle = match &st.source {
        UsageSource::Reading => format!("{} \u{b7} reading\u{2026}", range_label(st.range)),
        UsageSource::Read(at) => format!("{} \u{b7} updated {at}", range_label(st.range)),
        UsageSource::Off | UsageSource::Failed => range_label(st.range).to_owned(),
    };
    c.text(
        lay.subtitle,
        &subtitle,
        TextStyle::Body,
        TEXT_SECONDARY,
        Align::Start,
    );
    if visible(lay.pane, lay.segmented) {
        c.fill_round_rect(lay.segmented, 8.0, SURFACE_1);
        c.stroke_round_rect(lay.segmented, 8.0, 1.0, SEARCH_BORDER);
        for &(range, r) in &lay.segments {
            let active = range == st.range;
            if active {
                c.fill_round_rect(r, 6.0, SURFACE_3);
            } else if lit(st, UsageHit::Range(range)) {
                c.fill_round_rect(r, 6.0, SURFACE_2);
            }
            let color = if active { TEXT } else { TEXT_SECONDARY };
            c.text(
                r,
                segment_label(range),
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
        c.stroke_round_rect(lay.esc, 4.0, 1.0, CHIP_BORDER);
        c.text(
            lay.esc,
            "esc",
            TextStyle::Tiny,
            TEXT_SECONDARY,
            Align::Center,
        );
    }
}

pub(super) fn draw_empty_note(c: &mut Clip<'_>, lay: &UsageLayout, source: &UsageSource) {
    let r = lay.empty_note;
    if !visible(lay.pane, r) {
        return;
    }
    let (title, note) = match source {
        UsageSource::Reading => (
            "Reading the agents\u{2019} logs\u{2026}",
            "Claude Code and Codex CLI, on this computer only",
        ),
        UsageSource::Read(_) => (
            "No agent data yet",
            "Usage appears here once Claude Code or Codex CLI has worked",
        ),
        UsageSource::Off => (
            "Agent usage is off",
            "Set agent_usage = true in config.toml to turn it on",
        ),
        UsageSource::Failed => (
            "The agents\u{2019} logs could not be read",
            "Press F5 to try again",
        ),
    };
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
        TEXT_SECONDARY,
        Align::Center,
    );
}
