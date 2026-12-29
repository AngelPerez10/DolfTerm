//! AGENTS.

use dolf_render::{Align, Canvas, TextStyle};

use super::clip::Clip;
use super::providers::agent_color;
use super::rows::{
    ROW_RADIUS, agent_columns, draw_bar, draw_columns_head, draw_name, draw_skeleton_row,
    draw_values, row_rule,
};
use super::{draw_head, lit, ratio, rect};
use crate::chrome::theme::{ROW_HOVER, SESSION_ACTIVE, TEXT, TEXT_SECONDARY, USAGE_MINI};
use crate::views::usage::format::{format_cost, format_duration, format_tokens};
use crate::views::usage::layout::{
    AGENT_ROW_H, AGENT_ROWS_Y, HEAD_H, UsageHit, UsageLayout, UsageViewState, visible,
};
use crate::views::usage::model::{UsageData, UsageSummary};
use crate::views::usage::texts;

pub(super) fn draw_agents(
    c: &mut Clip<'_>,
    lay: &UsageLayout,
    sum: &UsageSummary,
    data: &UsageData,
    st: &UsageViewState,
) {
    let pane = lay.pane;
    let summary = texts::agents_summary(sum, st.empty);
    draw_head(c, lay.agents.head, texts::AGENTS, &summary);
    let b = lay.agents.body;
    let head_row = rect(b.x, b.y, b.w, HEAD_H);
    draw_columns_head(c, head_row, &agent_columns(head_row), "time");

    if lay.agent_rows.is_empty() {
        let row = rect(b.x, b.y + AGENT_ROWS_Y, b.w, AGENT_ROW_H);
        draw_skeleton_row(c, row, &agent_columns(row));
    }
    let max_input = sum.agents.iter().map(|a| a.input).max().unwrap_or(0);
    for (&(a, row), line) in lay.agent_rows.iter().zip(&sum.agents) {
        if !visible(pane, row) {
            continue;
        }
        let Some((name, logo)) = data.agents.get(a) else {
            continue;
        };
        row_rule(c, row);
        let selected = st.agent == Some(a);
        let dimmed = st.agent.is_some() && !selected;
        if selected || lit(st, UsageHit::Agent(a)) {
            c.fill_round_rect(
                row,
                ROW_RADIUS,
                if selected { SESSION_ACTIVE } else { ROW_HOVER },
            );
        }
        let cols = agent_columns(row);
        let (fg, bar) = if dimmed {
            (TEXT_SECONDARY, USAGE_MINI)
        } else {
            (TEXT, agent_color(*logo))
        };
        draw_name(c, cols.name, Some(*logo), fg, 20.0, name, fg);
        draw_bar(c, cols.bar, ratio(line.input, max_input), bar);
        let values = [
            (format_tokens(line.input), fg),
            (format_tokens(line.output), fg),
            (format_cost(line.cost), fg),
            (format_duration(line.ms), TEXT_SECONDARY),
        ];
        draw_values(c, &cols, values);
    }
    let note = lay.agent_note;
    if !st.empty && visible(pane, note) {
        c.text(
            rect(note.x + 8.0, note.y, (note.w - 8.0).max(0.0), note.h),
            texts::AGENTS_NOTE,
            TextStyle::Small,
            TEXT_SECONDARY,
            Align::Start,
        );
    }
}
