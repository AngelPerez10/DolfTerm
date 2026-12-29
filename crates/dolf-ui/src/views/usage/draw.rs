//! Drawing of Agent usage onto a `Canvas`. Nothing is drawn outside the pane: an element that
//! crosses its edge is clipped for fills or skipped for text and controls by [`Clip`].

mod agents;
mod clip;
mod header;
mod heat;
mod kpi;
mod limits;
mod models;
mod providers;
mod rows;
mod tokens;

use dolf_render::{Align, Canvas, RectF, TextStyle};

use super::layout::{UsageHit, UsageLayout, UsageViewState, visible};
use super::model::{UsageData, UsageSummary};
use crate::chrome::theme::{CHIP_BORDER, LABEL, TEXT_SECONDARY};
use agents::draw_agents;
use clip::Clip;
use header::{draw_empty_note, draw_header};
use heat::draw_heat;
use kpi::draw_kpis;
use limits::draw_limits;
use models::{draw_models, draw_tooltip};
use tokens::draw_tokens;

fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}

/// `v / max` in `0..=1`; 0 when `max` is 0.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn ratio(v: u64, max: u64) -> f32 {
    if max == 0 {
        0.0
    } else {
        (v as f64 / max as f64).clamp(0.0, 1.0) as f32
    }
}

#[allow(clippy::cast_precision_loss)]
fn count(n: usize) -> f32 {
    n as f32
}

fn lit(st: &UsageViewState, h: UsageHit) -> bool {
    st.hover == Some(h) || st.pressed == Some(h)
}

/// Draws the view laid out in `l` for the summary `s` of `d` (see `view_summary`). With
/// `st.empty` every value is "—" and no bar is drawn, whatever `s` holds. The MODELS tooltip
/// is drawn last.
pub fn draw_usage(
    c: &mut dyn Canvas,
    lay: &UsageLayout,
    sum: &UsageSummary,
    data: &UsageData,
    st: &UsageViewState,
) {
    draw_all(c, lay, sum, data, st);
}

/// [`draw_usage`], returning how many calls were dropped as misplaced (see [`Clip`]); the tests
/// require 0.
pub(super) fn draw_all(
    c: &mut dyn Canvas,
    lay: &UsageLayout,
    sum: &UsageSummary,
    data: &UsageData,
    st: &UsageViewState,
) -> usize {
    let c = &mut Clip {
        c,
        pane: lay.pane,
        misplaced: 0,
    };
    draw_header(c, lay, st);
    if st.empty {
        draw_empty_note(c, lay, &st.source);
    }
    // A plan window can be cached before any local token history exists.
    // No history is different from an observed zero in a selected range.
    let no_history = st.empty || (data.records.is_empty() && !data.limits.is_empty());
    draw_kpis(c, lay, sum, no_history);
    draw_limits(c, lay, data);
    draw_tokens(c, lay.tokens, sum, no_history);
    draw_heat(c, lay.heat, sum, no_history);
    draw_models(c, lay, sum, data, st);
    draw_agents(c, lay, sum, data, st);
    if !st.empty {
        draw_tooltip(c, lay, sum, data, st);
    }
    c.misplaced
}

/// "LABEL ──── summary": the label on the left, a hairline, the summary on the right.
fn draw_head(c: &mut Clip<'_>, r: RectF, label: &str, summary: &str) {
    if !visible(c.pane, r) {
        return;
    }
    let lw = c.measure(label, TextStyle::Label).min(r.w);
    c.text(
        rect(r.x, r.y, lw, r.h),
        label,
        TextStyle::Label,
        LABEL,
        Align::Start,
    );
    let sw = c
        .measure(summary, TextStyle::Small)
        .min((r.w - lw - 24.0).max(0.0));
    if sw > 0.0 {
        c.text(
            rect(r.x + r.w - sw, r.y, sw, r.h),
            summary,
            TextStyle::Small,
            TEXT_SECONDARY,
            Align::End,
        );
    }
    let from = r.x + lw + 12.0;
    let to = r.x + r.w - if sw > 0.0 { sw + 12.0 } else { 0.0 };
    if to > from {
        let y = r.y + r.h / 2.0;
        c.line((from, y), (to, y), 1.0, CHIP_BORDER);
    }
}
