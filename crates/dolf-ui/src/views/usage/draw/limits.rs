//! PLAN LIMITS.

use dolf_render::{Align, Canvas, LogoId, RectF, TextStyle};

use super::clip::Clip;
use super::rows::{draw_bar, draw_name};
use super::{draw_head, ratio, rect};
use crate::chrome::theme::{AGENT_BAR, LIMIT_HIGH, SURFACE_3, TEXT, TEXT_SECONDARY};
use crate::views::usage::layout::{UsageLayout, visible};
use crate::views::usage::model::{UsageData, UsageLimit};
use crate::views::usage::texts;

const LOGO: f32 = 16.0;
/// What a name takes besides its text.
const NAME_CHROME_W: f32 = LOGO + 10.0;
const MIN_NAME_W: f32 = 210.0;
const MIN_BAR_W: f32 = 40.0;
const USED_W: f32 = 72.0;
const RESETS_W: f32 = 164.0;

/// A limit as its row says it.
struct Line<'d> {
    limit: &'d UsageLimit,
    logo: LogoId,
    name: String,
    row: RectF,
}

/// PLAN LIMITS: how much of each window of a plan is spent, and when it starts again.
pub(super) fn draw_limits(c: &mut Clip<'_>, lay: &UsageLayout, data: &UsageData) {
    if lay.limit_rows.is_empty() {
        if lay.limits.head.h > 0.0 {
            draw_head(c, lay.limits.head, texts::LIMITS.0, "");
            c.text(
                lay.limits.body,
                "No current plan limits reported",
                TextStyle::Body,
                TEXT_SECONDARY,
                Align::Start,
            );
        }
        return;
    }
    let (head, note) = texts::LIMITS;
    draw_head(c, lay.limits.head, head, note);
    let lines = lay.limit_rows.iter().filter_map(|&(i, row)| {
        let limit = data.limits.get(i)?;
        let (_, logo) = data.agents.get(limit.agent)?;
        Some(Line {
            limit,
            logo: *logo,
            name: texts::limit_name(data, limit)?,
            row,
        })
    });
    let lines: Vec<Line<'_>> = lines.collect();
    // The bars start together, after the longest name.
    let longest = lines
        .iter()
        .map(|l| c.measure(&l.name, TextStyle::Body))
        .fold(0.0, f32::max);
    let name_w = (NAME_CHROME_W + longest).max(MIN_NAME_W);
    for line in lines.iter().filter(|l| visible(lay.pane, l.row)) {
        draw_limit(c, line, name_w);
    }
}

fn draw_limit(c: &mut Clip<'_>, line: &Line<'_>, name_w: f32) {
    let (row, limit) = (line.row, line.limit);
    let right = row.x + row.w - 8.0;
    // The reset goes first when there is no room for everything.
    let resets_w = if row.w >= 480.0 { RESETS_W } else { 0.0 };
    let used_x = right - resets_w - USED_W;
    let name_x = row.x + 8.0;
    let room = (used_x - 12.0 - name_x).max(0.0);
    let name_w = name_w.min(room);
    draw_name(
        c,
        rect(name_x, row.y, name_w, row.h),
        Some(line.logo),
        TEXT,
        LOGO,
        &line.name,
        TEXT,
    );
    let bar = rect(name_x + name_w + 8.0, row.y, room - name_w - 8.0, row.h);
    if bar.w >= MIN_BAR_W {
        let color = if limit.used_permille >= 900 {
            LIMIT_HIGH
        } else {
            AGENT_BAR
        };
        draw_bar(c, bar, 1.0, SURFACE_3);
        draw_bar(c, bar, ratio(limit.used_permille.into(), 1000), color);
    }
    let [used, resets] = texts::limit_state(limit);
    let texts = [
        (used_x, USED_W, used, TEXT),
        (right - resets_w, resets_w, resets, TEXT_SECONDARY),
    ];
    for (x, w, text, color) in texts {
        let at = rect(x, row.y, w, row.h);
        c.text(at, &text, TextStyle::Body, color, Align::End);
    }
}
