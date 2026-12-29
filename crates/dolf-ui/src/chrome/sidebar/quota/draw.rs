//! Hit targets and progress rings for the installed agents.

use std::f32::consts::TAU;

use dolf_render::{Canvas, LogoId, RectF};

use super::super::{AGENT_STRIDE, SidebarParts};
use super::{Meters, card, fraction, spent_color};
use crate::chrome::ChromeLayout;
use crate::chrome::theme::{BAR_BORDER, MINI_BAR};
use crate::views::usage::UsageLimit;

const RADIUS: f32 = 12.5;
const STROKE: f32 = 2.0;

/// The same centre drives the logo, its progress ring and the hover target.
pub(in crate::chrome::sidebar) fn center(parts: &SidebarParts, index: usize) -> (f32, f32) {
    let offset = f32::from(u16::try_from(index).unwrap_or_default()) * AGENT_STRIDE;
    (parts.list.x + 20.0 + offset, parts.footer_y + 21.0)
}

/// Hover only. This does not turn the logo into a clickable button or take focus.
#[must_use]
pub fn meter_at(l: &ChromeLayout, logos: &[LogoId], at: (f32, f32)) -> Option<LogoId> {
    let parts = l.sidebar_parts?;
    logos.iter().enumerate().find_map(|(index, &logo)| {
        let (x, y) = center(&parts, index);
        ((at.0 - x).abs() <= 15.0 && (at.1 - y).abs() <= 17.0).then_some(logo)
    })
}

fn ring(c: &mut dyn Canvas, (x, y): (f32, f32), limit: Option<&UsageLimit>, hot: bool) {
    let circle = RectF {
        x: x - RADIUS,
        y: y - RADIUS,
        w: RADIUS * 2.0,
        h: RADIUS * 2.0,
    };
    let track = if hot { MINI_BAR } else { BAR_BORDER };
    if let Some(full) = limit.filter(|l| l.used_permille >= 1000) {
        c.stroke_round_rect(circle, RADIUS, STROKE, spent_color(full));
        return;
    }
    c.stroke_round_rect(
        circle,
        RADIUS,
        if limit.is_some() { STROKE } else { 1.0 },
        track,
    );
    let Some(limit) = limit.filter(|l| l.used_permille > 0) else {
        return;
    };
    let point = |angle: f32| {
        let (sin, cos) = angle.sin_cos();
        (x + RADIUS * sin, y - RADIUS * cos)
    };
    // Short overlapping chords approximate the native canvas arc at all three scales.
    let end = TAU * fraction(limit.used_permille);
    let color = spent_color(limit);
    let mut start = 0.0_f32;
    while start < end {
        let next = (start + TAU / 40.0).min(end);
        c.line(point((start - 0.025).max(0.0)), point(next), STROKE, color);
        start = next;
    }
}

/// Draw after the sidebar and the view so a floating chart cannot be obscured.
pub fn draw_meters(
    c: &mut dyn Canvas,
    l: &ChromeLayout,
    logos: &[LogoId],
    meters: &Meters,
    hover: Option<LogoId>,
    now: i64,
) {
    let Some(parts) = l.sidebar_parts else { return };
    for (index, &logo) in logos.iter().enumerate() {
        let hot = hover == Some(logo);
        let limit = meters.primary(logo, now);
        if limit.is_some() || hot || matches!(logo, LogoId::Claude | LogoId::OpenAi) {
            ring(c, center(&parts, index), limit, hot);
        }
    }
    if let Some(logo) = hover
        && let Some(index) = logos.iter().position(|id| *id == logo)
    {
        card::draw(c, l.client, center(&parts, index), meters, logo, now);
    }
}
