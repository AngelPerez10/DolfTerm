//! AGENTS.

use dolf_render::{Align, Canvas, TextStyle};

use super::clip::Clip;
use super::rows::{ROW_RADIUS, columns, draw_bar, draw_columns_head, draw_name, draw_skeleton_row};
use super::{DASH, draw_head, lit, plural, ratio, rect};
use crate::chrome::theme::{AGENT_BAR, MINI_BAR, ROW_HOVER, TEXT, TEXT_SECONDARY};
use crate::views::usage::format::{format_cost, format_duration, format_tokens};
use crate::views::usage::layout::{
    AGENT_ROW_H, HEAD_H, UsageHit, UsageLayout, UsageViewState, visible,
};
use crate::views::usage::model::{UsageData, UsageSummary};

pub(super) fn draw_agents(
    c: &mut Clip<'_>,
    lay: &UsageLayout,
    sum: &UsageSummary,
    data: &UsageData,
    st: &UsageViewState,
) {
    let pane = lay.pane;
    let summary = if st.empty {
        DASH.to_owned()
    } else {
        plural(sum.agents.len(), "agent", "agents")
    };
    draw_head(c, pane, lay.agents.head, "AGENTS", &summary);
    let b = lay.agents.body;
    let head_row = rect(b.x, b.y, b.w, HEAD_H);
    draw_columns_head(c, head_row, &columns(head_row, 170.0, 52.0), "time");

    if lay.agent_rows.is_empty() {
        let row = rect(b.x, b.y + HEAD_H + 4.0, b.w, AGENT_ROW_H);
        draw_skeleton_row(c, row, &columns(row, 170.0, 52.0));
    }
    let max_input = sum.agents.iter().map(|a| a.input).max().unwrap_or(0);
    for (&(a, row), line) in lay.agent_rows.iter().zip(&sum.agents) {
        if !visible(pane, row) {
            continue;
        }
        let Some((name, logo)) = data.agents.get(a) else {
            continue;
        };
        let selected = st.agent == Some(a);
        let dimmed = st.agent.is_some() && !selected;
        if selected || lit(st, UsageHit::Agent(a)) {
            c.fill_round_rect(row, ROW_RADIUS, ROW_HOVER);
        }
        let cols = columns(row, 170.0, 52.0);
        let (fg, bar) = if dimmed {
            (TEXT_SECONDARY, MINI_BAR)
        } else {
            (TEXT, AGENT_BAR)
        };
        draw_name(c, cols.name, Some(*logo), fg, 18.0, name, fg);
        draw_bar(c, cols.bar, ratio(line.input, max_input), bar);
        let vals = [
            (format_tokens(line.input), fg),
            (format_tokens(line.output), fg),
            (format_cost(line.cost), fg),
            (format_duration(line.ms), TEXT_SECONDARY),
        ];
        for (r, (v, color)) in cols.values.iter().zip(vals) {
            c.text(*r, &v, TextStyle::Body, color, Align::End);
        }
    }
    let note = lay.agent_note;
    if !st.empty && visible(pane, note) {
        c.text(
            rect(note.x + 8.0, note.y, (note.w - 8.0).max(0.0), note.h),
            "click one to see only its usage",
            TextStyle::Small,
            TEXT_SECONDARY,
            Align::Start,
        );
    }
}
