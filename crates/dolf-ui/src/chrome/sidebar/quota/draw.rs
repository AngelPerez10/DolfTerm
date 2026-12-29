//! Hit targets and progress rings for the installed agents.

use std::f32::consts::TAU;

use dolf_render::{Canvas, Color, LogoId, RectF};

use super::super::{AGENT_STRIDE, SidebarParts, draw_agent};
use super::{Meters, card, fraction, left, spent_color};
use crate::chrome::ChromeLayout;
use crate::chrome::theme::{DISABLED, SESSION_ACTIVE, SURFACE_1};
use crate::views::usage::UsageLimit;

const RADIUS: f32 = 5.5;
const STROKE: f32 = 2.0;
/// From the centre of the logo to the one of its ring, over its corner.
const CORNER: (f32, f32) = (8.5, -8.5);
/// Side of the square under the logo with the pointer.
const HOT: f32 = 32.0;

/// The same centre drives the logo, its progress ring and the hover target.
pub(in crate::chrome::sidebar) fn center(parts: &SidebarParts, index: usize) -> (f32, f32) {
    let offset = f32::from(u16::try_from(index).unwrap_or_default()) * AGENT_STRIDE;
    (parts.list.x + 20.0 + offset, parts.footer_y + 21.0)
}

/// Hover only, without a gap from one logo to the next. This does not turn the logo into a clickable button or take focus.
#[must_use]
pub fn meter_at(l: &ChromeLayout, logos: &[LogoId], at: (f32, f32)) -> Option<LogoId> {
    let parts = l.sidebar_parts?;
    logos.iter().enumerate().find_map(|(index, &logo)| {
        let (x, y) = center(&parts, index);
        ((at.0 - x).abs() <= AGENT_STRIDE / 2.0 && (at.1 - y).abs() <= 17.0).then_some(logo)
    })
}

/// What is left of `limit`, clockwise from the top; a thin ring if it is not known, or if nothing
/// is left.
fn ring(c: &mut dyn Canvas, logo: (f32, f32), limit: Option<&UsageLimit>, under: Color) {
    let (x, y) = (logo.0 + CORNER.0, logo.1 + CORNER.1);
    let circle = |radius: f32| RectF {
        x: x - radius,
        y: y - radius,
        w: radius * 2.0,
        h: radius * 2.0,
    };
    // Apart from the logo.
    c.fill_round_rect(circle(RADIUS + 1.0), RADIUS + 1.0, under);
    let part = limit.map_or(0, |l| left(l.used_permille));
    let color = limit.map_or(DISABLED, spent_color);
    match part {
        0 => return c.stroke_round_rect(circle(RADIUS), RADIUS, 1.0, color),
        1000 => return c.stroke_round_rect(circle(RADIUS), RADIUS, STROKE, color),
        _ => c.stroke_round_rect(circle(RADIUS), RADIUS, STROKE, DISABLED),
    }
    // Along the middle of the stroke, which is inside the circle.
    let radius = RADIUS - STROKE / 2.0;
    let point = |angle: f32| {
        let (sin, cos) = angle.sin_cos();
        (x + radius * sin, y - radius * cos)
    };
    // Short overlapping chords approximate the native canvas arc at all three scales.
    let end = TAU * fraction(part);
    let mut start = 0.0_f32;
    while start < end {
        let next = (start + TAU / 24.0).min(end);
        c.line(point((start - 0.06).max(0.0)), point(next), STROKE, color);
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
        let at = center(&parts, index);
        if hot {
            let r = RectF {
                x: at.0 - HOT / 2.0,
                y: at.1 - HOT / 2.0,
                w: HOT,
                h: HOT,
            };
            c.fill_round_rect(r, 7.0, SESSION_ACTIVE);
            draw_agent(c, logo, at);
        }
        if limit.is_some() || matches!(logo, LogoId::Claude | LogoId::OpenAi) {
            ring(c, at, limit, if hot { SESSION_ACTIVE } else { SURFACE_1 });
        }
    }
    if let Some(logo) = hover
        && let Some(index) = logos.iter().position(|id| *id == logo)
    {
        card::draw(c, l.client, center(&parts, index), meters, logo, now);
    }
}
