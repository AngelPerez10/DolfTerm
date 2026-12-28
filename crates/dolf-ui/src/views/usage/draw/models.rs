//! MODELS and the tooltip of its rows.

use dolf_render::{Align, Canvas, TextStyle};

use super::clip::Clip;
use super::providers::{draw_providers, provider_color, provider_logo, provider_name};
use super::rows::{ROW_RADIUS, columns, draw_bar, draw_columns_head, draw_name, draw_skeleton_row};
use super::{DASH, draw_head, lit, plural, ratio, rect};
use crate::chrome::theme::{ROW_HOVER, TEXT, TEXT_SECONDARY, TOOLTIP_BG, TOOLTIP_STROKE};
use crate::views::usage::format::{format_cost, format_count, format_tokens};
use crate::views::usage::layout::{
    MODEL_COLUMNS_Y, MODEL_ROW_H, UsageHit, UsageLayout, UsageViewState, visible,
};
use crate::views::usage::model::{UsageData, UsageSummary};

const TOOLTIP_RADIUS: f32 = 8.0;

pub(super) fn draw_models(
    c: &mut Clip<'_>,
    lay: &UsageLayout,
    sum: &UsageSummary,
    data: &UsageData,
    st: &UsageViewState,
) {
    let pane = lay.pane;
    let empty = st.empty;
    let summary = if empty {
        DASH.to_owned()
    } else {
        plural(sum.models.len(), "model", "models")
    };
    draw_head(c, pane, lay.models.head, "MODELS", &summary);
    let b = lay.models.body;

    draw_providers(c, pane, b, sum, empty);

    let head_row = rect(b.x, b.y + MODEL_COLUMNS_Y, b.w, 16.0);
    draw_columns_head(c, head_row, &columns(head_row, 200.0, 44.0), "tasks");

    if lay.model_rows.is_empty() {
        let row = rect(
            b.x,
            lay.models.body.y + MODEL_COLUMNS_Y + 22.0,
            b.w,
            MODEL_ROW_H,
        );
        draw_skeleton_row(c, row, &columns(row, 200.0, 44.0));
        return;
    }
    let max_input = sum.models.iter().map(|m| m.input).max().unwrap_or(0);
    for (&(m, row), line) in lay.model_rows.iter().zip(&sum.models) {
        if !visible(pane, row) {
            continue;
        }
        let Some((name, provider)) = data.models.get(m) else {
            continue;
        };
        if lit(st, UsageHit::Model(m)) {
            c.fill_round_rect(row, ROW_RADIUS, ROW_HOVER);
        }
        let cols = columns(row, 200.0, 44.0);
        draw_name(
            c,
            cols.name,
            provider_logo(*provider),
            provider_color(*provider),
            16.0,
            name,
            TEXT,
        );
        draw_bar(
            c,
            cols.bar,
            ratio(line.input, max_input),
            provider_color(*provider),
        );
        let vals = [
            (format_tokens(line.input), TEXT),
            (format_tokens(line.output), TEXT),
            (format_cost(line.cost), TEXT),
            (format_count(line.tasks), TEXT_SECONDARY),
        ];
        for (r, (v, color)) in cols.values.iter().zip(vals) {
            c.text(*r, &v, TextStyle::Body, color, Align::End);
        }
    }
    if visible(pane, lay.more) {
        let more = sum.models.len().saturating_sub(lay.model_rows.len());
        let name = columns(lay.more, 200.0, 44.0).name;
        c.text(
            rect(name.x + 26.0, name.y, (lay.more.w - 34.0).max(0.0), name.h),
            &format!(
                "{} more",
                format_count(u64::try_from(more).unwrap_or(u64::MAX))
            ),
            TextStyle::Small,
            TEXT_SECONDARY,
            Align::Start,
        );
    }
}

/// The MODELS tooltip of the hovered row: name and provider, then input, output, cost and tasks.
/// Kept inside the pane: below the row, above it if there is no room, then clamped.
pub(super) fn draw_tooltip(
    c: &mut Clip<'_>,
    lay: &UsageLayout,
    sum: &UsageSummary,
    data: &UsageData,
    st: &UsageViewState,
) {
    let Some(UsageHit::Model(model)) = st.hover else {
        return;
    };
    let pane = lay.pane;
    let Some(&(_, row)) = lay
        .model_rows
        .iter()
        .find(|(i, r)| *i == model && visible(pane, *r))
    else {
        return;
    };
    let (Some((name, provider)), Some(line)) = (
        data.models.get(model),
        sum.models.iter().find(|x| x.id == model),
    ) else {
        return;
    };
    let line1 = format!("{name} \u{b7} {}", provider_name(*provider));
    let line2 = format!(
        "input {} \u{b7} output {} \u{b7} {} \u{b7} {} tasks",
        format_tokens(line.input),
        format_tokens(line.output),
        format_cost(line.cost),
        format_count(line.tasks)
    );
    let text_w = c
        .measure(&line1, TextStyle::BodySemi)
        .max(c.measure(&line2, TextStyle::Small));
    let tip_w = (text_w + 24.0).min(360.0).min(pane.w - 8.0);
    let tip_h = 60.0;
    if tip_w <= 24.0 || tip_h > pane.h - 8.0 {
        return;
    }
    let below = row.y + row.h + 4.0;
    let y = if below + tip_h <= pane.y + pane.h - 4.0 {
        below
    } else {
        row.y - 4.0 - tip_h
    };
    let y = y.clamp(pane.y + 4.0, pane.y + pane.h - 4.0 - tip_h);
    let x = (row.x + 34.0).clamp(pane.x + 4.0, pane.x + pane.w - 4.0 - tip_w);
    let tip = rect(x, y, tip_w, tip_h);
    c.fill_round_rect(tip, TOOLTIP_RADIUS, TOOLTIP_BG);
    c.stroke_round_rect(tip, TOOLTIP_RADIUS, 1.0, TOOLTIP_STROKE);
    c.text(
        rect(x + 12.0, y + 12.0, tip_w - 24.0, 18.0),
        &line1,
        TextStyle::BodySemi,
        TEXT,
        Align::Start,
    );
    c.text(
        rect(x + 12.0, y + 32.0, tip_w - 24.0, 16.0),
        &line2,
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::Start,
    );
}
