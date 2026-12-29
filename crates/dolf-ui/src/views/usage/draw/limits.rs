//! Plan windows share one panel. Keep reset times visible even in a narrow pane.

use dolf_render::{Align, Canvas, LogoId, RectF, TextStyle};

use super::clip::Clip;
use super::providers::agent_color;
use super::rows::draw_bar;
use super::{draw_head, ratio, rect};
use crate::chrome::theme::{TEXT, USAGE_MUTED, USAGE_WARNING};
use crate::views::usage::layout::{LIMIT_COLUMN_MIN, LIMIT_COMPACT_H, UsageLayout};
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
    let compact = cell.h <= LIMIT_COMPACT_H;
    let icon = if compact { 22.0 } else { 24.0 };
    let indent = icon + 10.0;
    let right = cell.x + cell.w;
    let full = c.measure(name, TextStyle::BodySemi);
    let large = c.measure(&used, TextStyle::KpiSmall);

    // A model-specific window keeps the agent and the interval on the first line.
    let split = if limit.window.contains(" · ") && indent + full + 12.0 + large > cell.w {
        name.rsplit_once(" · ")
    } else {
        None
    };
    let label = split.map_or(name, |(title, _)| title);
    let label_w = if split.is_some() {
        c.measure(label, TextStyle::BodySemi)
    } else {
        full
    };
    let space = cell.w - indent - label_w - 8.0;
    let style = if cell.w >= LIMIT_COLUMN_MIN && large <= space {
        TextStyle::KpiSmall
    } else if c.measure(&used, TextStyle::Title) <= space {
        TextStyle::Title
    } else {
        TextStyle::BodySemi
    };
    let used_w = c.measure(&used, style).min(cell.w);
    let content_h = cell.h - 14.0;
    let title_h = content_h * 0.5;
    let x = cell.x + indent;
    if cell.w >= icon {
        c.logo(
            logo,
            rect(cell.x, cell.y + (content_h - icon) * 0.5, icon, icon),
        );
    }
    let title_w = (right - used_w - 8.0 - x).max(0.0);
    let title = rect(x, cell.y, title_w, title_h);
    c.text(title, label, TextStyle::BodySemi, TEXT, Align::Start);

    let y = cell.y + title_h;
    let amount_h = if let Some((_, model)) = split {
        draw_model_reset(c, title, label_w, right, model, &reset);
        title_h
    } else {
        let reset_style = if c.measure(&reset, TextStyle::Small) <= title_w {
            TextStyle::Small
        } else {
            TextStyle::Tiny
        };
        c.text(
            rect(x, y, title_w, title_h),
            &reset,
            reset_style,
            USAGE_MUTED,
            Align::Start,
        );
        content_h
    };
    c.text(
        rect(right - used_w, cell.y, used_w, amount_h),
        &used,
        style,
        if high { USAGE_WARNING } else { TEXT },
        Align::End,
    );
    let track = rect(cell.x, cell.y + cell.h - 6.0, cell.w, 6.0);
    draw_bar(c, track, ratio(limit.used_permille.into(), 1000), color);
}

/// Keep the full model below the interval, sharing the line with the reset when possible.
fn draw_model_reset(
    c: &mut Clip<'_>,
    title: RectF,
    label_w: f32,
    right: f32,
    model: &str,
    reset: &str,
) {
    let y = title.y + title.h;
    let width = (right - title.x).max(0.0);
    let reset_w = c.measure(reset, TextStyle::Tiny).min(width);
    let share = (width - reset_w - 8.0).max(0.0);
    let full = c.measure(model, TextStyle::Body);
    let (model_w, reset_right, reset_y) = if full > share && label_w + 12.0 + reset_w <= title.w {
        (width, title.x + title.w, title.y)
    } else {
        (share, right, y)
    };
    let style = if full <= model_w {
        TextStyle::Body
    } else {
        TextStyle::Small
    };
    c.text(
        rect(title.x, y, model_w, title.h),
        model,
        style,
        USAGE_MUTED,
        Align::Start,
    );
    c.text(
        rect(reset_right - reset_w, reset_y, reset_w, title.h),
        reset,
        TextStyle::Tiny,
        USAGE_MUTED,
        Align::End,
    );
}
