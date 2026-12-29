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

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};

use super::layout::{
    LIMIT_PAD, Section, UsageHit, UsageLayout, UsageViewState, chart_pad, visible,
};
use super::model::{UsageData, UsageSummary};
use crate::chrome::theme::{CARD_BG, CARD_STROKE, LABEL, USAGE_BG, USAGE_MUTED};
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
    c.fill_rect(lay.pane, USAGE_BG);
    draw_header(c, lay, st);
    if st.empty {
        draw_empty_note(c, lay, &st.source);
    }
    // A plan window can be cached before any local token history exists.
    // No history is different from an observed zero in a selected range.
    let no_history = st.empty || (data.records.is_empty() && !data.limits.is_empty());
    panel(c, lay.limits, LIMIT_PAD);
    draw_limits(c, lay, data);
    draw_kpis(c, lay, sum, no_history);
    let pad = chart_pad(lay.pane.w);
    panel(c, lay.tokens, pad);
    panel(c, lay.heat, pad);
    draw_tokens(c, lay.tokens, sum, no_history);
    draw_heat(c, lay.heat, sum, no_history);
    draw_models(c, lay, sum, data, st);
    draw_agents(c, lay, sum, data, st);
    if !st.empty {
        draw_tooltip(c, lay, sum, data, st);
    }
    c.misplaced
}

/// Section titles stay on the same baseline as their right-aligned summaries.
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
    let room = (r.w - lw - 12.0).max(0.0);
    if room > 0.0 && !summary.is_empty() {
        let style = if c.measure(summary, TextStyle::Small) <= room {
            TextStyle::Small
        } else {
            TextStyle::Tiny
        };
        c.text(
            rect(r.x + r.w - room, r.y, room, r.h),
            summary,
            style,
            USAGE_MUTED,
            Align::End,
        );
    }
}

/// One outline around a group, clipped together with its contents when scrolling.
fn panel(c: &mut Clip<'_>, section: Section, pad: f32) {
    if section.head.w <= 0.0 {
        return;
    }
    let top = section.head.y - pad;
    let bottom = section.body.y + section.body.h + pad;
    let r = rect(
        section.head.x - pad,
        top,
        section.head.w + 2.0 * pad,
        bottom - top,
    );
    panel_layer(c, r, 12.0, CARD_STROKE);
    panel_layer(c, r.inset(1.0), 11.0, CARD_BG);
}

/// Keep the visible corners rounded when the opposite edge scrolls out of the pane.
fn panel_layer(c: &mut Clip<'_>, bounds: RectF, radius: f32, color: Color) {
    let Some(part) = c.slice(bounds) else { return };
    let above = bounds.y < part.y;
    let below = bounds.y + bounds.h > c.pane.y + c.pane.h;
    if (above && below) || part.h < radius * 2.0 {
        c.fill_rect(part, color);
        return;
    }
    c.fill_round_rect(part, radius, color);
    if above || below {
        let y = if above {
            part.y
        } else {
            part.y + part.h - radius
        };
        c.fill_rect(rect(part.x, y, part.w, radius), color);
    }
}
