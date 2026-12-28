//! PLAN LIMITS.

use dolf_render::{Align, Canvas, TextStyle};

use super::clip::Clip;
use super::rows::{draw_bar, draw_name};
use super::{draw_head, ratio, rect};
use crate::chrome::theme::{AGENT_BAR, LIMIT_HIGH, SURFACE_3, TEXT, TEXT_SECONDARY};
use crate::views::usage::layout::{UsageLayout, visible};
use crate::views::usage::model::UsageData;

/// PLAN LIMITS: how much of each window of a plan is spent, and when it starts again.
pub(super) fn draw_limits(c: &mut Clip<'_>, lay: &UsageLayout, data: &UsageData) {
    if lay.limit_rows.is_empty() {
        return;
    }
    let pane = lay.pane;
    draw_head(
        c,
        pane,
        lay.limits.head,
        "PLAN LIMITS",
        "as the agent last said",
    );
    for &(i, row) in &lay.limit_rows {
        if !visible(pane, row) {
            continue;
        }
        let Some((limit, (name, logo))) = data
            .limits
            .get(i)
            .and_then(|l| Some((l, data.agents.get(l.agent)?)))
        else {
            continue;
        };
        let used = format!("{}% used", (limit.used_permille + 5) / 10);
        let resets = format!("resets {}", limit.resets);
        let right = row.x + row.w - 8.0;
        let used_w = 72.0;
        // The reset goes first when there is no room for everything.
        let resets_w = if row.w >= 480.0 { 164.0 } else { 0.0 };
        let used_x = right - resets_w - used_w;
        let name_x = row.x + 8.0;
        let room = (used_x - 12.0 - name_x).max(0.0);
        let name_w = room.min(210.0);
        draw_name(
            c,
            rect(name_x, row.y, name_w, row.h),
            Some(*logo),
            TEXT,
            16.0,
            &format!("{name} \u{b7} {}", limit.window),
            TEXT,
        );
        let bar = rect(name_x + name_w + 8.0, row.y, room - name_w - 8.0, row.h);
        if bar.w >= 40.0 {
            let color = if limit.used_permille >= 900 {
                LIMIT_HIGH
            } else {
                AGENT_BAR
            };
            draw_bar(c, bar, 1.0, SURFACE_3);
            draw_bar(c, bar, ratio(limit.used_permille.into(), 1000), color);
        }
        let texts = [
            (rect(used_x, row.y, used_w, row.h), &used, TEXT),
            (
                rect(right - resets_w, row.y, resets_w, row.h),
                &resets,
                TEXT_SECONDARY,
            ),
        ];
        for (r, s, color) in texts {
            c.text(r, s, TextStyle::Body, color, Align::End);
        }
    }
}
