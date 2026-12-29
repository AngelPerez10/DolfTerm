//! Plan windows share one panel. Keep reset times visible even in a narrow pane.

use dolf_render::{Align, Canvas, LogoId, RectF, TextStyle};

use super::clip::Clip;
use super::providers::agent_color;
use super::rows::{draw_bar, draw_name};
use super::{draw_head, ratio, rect};
use crate::chrome::theme::{CARD_STROKE, TEXT, USAGE_MUTED, USAGE_WARNING};
use crate::views::usage::layout::{LIMIT_COMPACT_H, LIMIT_GAP, UsageLayout};
use crate::views::usage::model::{UsageData, UsageLimit};
use crate::views::usage::texts;

pub(super) fn draw_limits(c: &mut Clip<'_>, lay: &UsageLayout, data: &UsageData) {
    let limits = lay.limits;
    if limits.head.w <= 0.0 {
        return;
    }
    if lay.limit_rows.is_empty() {
        draw_head(c, limits.head, texts::LIMITS.0, "");
        c.text(
            limits.body,
            "No current plan limits reported",
            TextStyle::Body,
            USAGE_MUTED,
            Align::Start,
        );
        return;
    }
    let (head, note) = texts::LIMITS;
    draw_head(c, limits.head, head, note);
    for &(i, cell) in &lay.limit_rows {
        if c.slice(cell).is_none() {
            continue;
        }
        let Some(limit) = data.limits.get(i) else {
            continue;
        };
        let Some((_, logo)) = data.agents.get(limit.agent) else {
            continue;
        };
        let Some(name) = texts::limit_name(data, limit) else {
            continue;
        };
        if cell.x > limits.body.x {
            let x = cell.x - LIMIT_GAP / 2.0;
            c.plot(rect(x, cell.y, 1.0, cell.h), 0.0, CARD_STROKE);
        }
        draw_limit(c, cell, *logo, limit, &name);
    }
}

fn draw_limit(c: &mut Clip<'_>, cell: RectF, logo: LogoId, limit: &UsageLimit, name: &str) {
    let [used, reset] = texts::limit_state(limit);
    let high = limit.is_high();
    let color = if high {
        USAGE_WARNING
    } else {
        agent_color(logo)
    };
    let used_w = c.measure(&used, TextStyle::BodySemi).min(cell.w);
    let name_w = (cell.w - used_w - 10.0).max(0.0);
    let compact = cell.h <= LIMIT_COMPACT_H;
    let size = if compact { 18.0 } else { 21.0 };
    let title = rect(cell.x, cell.y, name_w, 22.0);
    // Long model-specific windows keep the agent and period together on the first line.
    let extra = if !compact
        && limit.window.contains(" · ")
        && c.measure(name, TextStyle::Body) + size + 10.0 > name_w
    {
        name.rsplit_once(" · ")
    } else {
        None
    };
    let label = extra.map_or(name, |(period, _)| period);
    draw_name(c, title, Some(logo), TEXT, size, label, TEXT);
    let right = cell.x + cell.w;
    c.text(
        rect(right - used_w, cell.y, used_w, title.h),
        &used,
        TextStyle::BodySemi,
        if high { USAGE_WARNING } else { TEXT },
        Align::End,
    );
    if let Some((_, model)) = extra {
        c.text(
            rect(cell.x, cell.y + 21.0, cell.w, 15.0),
            model,
            TextStyle::Body,
            USAGE_MUTED,
            Align::Start,
        );
    }
    let fraction = ratio(limit.used_permille.into(), 1000);
    if compact || extra.is_some() {
        let y = cell.y + cell.h - 17.0;
        let reset_w = c.measure(&reset, TextStyle::Tiny).max(137.0).min(cell.w);
        let track = rect(cell.x, y, (cell.w - reset_w - 12.0).max(0.0), 16.0);
        draw_bar(c, track, fraction, color);
        c.text(
            rect(right - reset_w, y, reset_w, 16.0),
            &reset,
            TextStyle::Tiny,
            USAGE_MUTED,
            Align::End,
        );
    } else {
        draw_bar(
            c,
            rect(cell.x, cell.y + 25.0, cell.w, 14.0),
            fraction,
            color,
        );
        c.text(
            rect(cell.x, cell.y + 41.0, cell.w, 16.0),
            &reset,
            TextStyle::Small,
            USAGE_MUTED,
            Align::Start,
        );
    }
}
