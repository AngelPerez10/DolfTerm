//! WHEN THEY WORK.

use dolf_render::{Align, Canvas, TextStyle};

use super::clip::Clip;
use super::{DASH, count, draw_head, rect};
use crate::chrome::theme::{HEAT, TEXT_SECONDARY};
use crate::views::usage::layout::{
    HEAT_AXIS_Y, HEAT_CELL_H, HEAT_GAP, HEAT_LEGEND_Y, Section, visible,
};
use crate::views::usage::model::UsageSummary;

/// Width of the weekday letters left of the heat map.
const HEAT_LABEL_W: f32 = 17.0;

const LEGEND_SQUARE: f32 = 10.0;

const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

const DAY_LETTERS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];

/// Shade of each heat cell: 0 for no activity, then 1..=5 by quintile of the active cells.
fn heat_levels(heat: &[[u64; 24]; 7]) -> [[usize; 24]; 7] {
    let mut active: Vec<u64> = heat.iter().flatten().copied().filter(|&v| v > 0).collect();
    active.sort_unstable();
    let n = active.len();
    let mut out = [[0; 24]; 7];
    for (w, row) in heat.iter().enumerate() {
        for (h, &v) in row.iter().enumerate() {
            if v > 0 {
                let below = active.partition_point(|&x| x < v);
                // The hottest cells always get the top shade, even when every active cell
                // has the same value.
                out[w][h] = if Some(&v) == active.last() {
                    5
                } else {
                    (1 + below * 5 / n.max(1)).min(5)
                };
            }
        }
    }
    out
}

pub(super) fn draw_heat(c: &mut Clip<'_>, sec: Section, sum: &UsageSummary, empty: bool) {
    let pane = c.pane;
    let summary = match sum.busiest {
        Some((w, h)) if !empty => format!(
            "most active {} {h} h",
            DAYS.get(usize::from(w)).copied().unwrap_or(DASH)
        ),
        _ => format!("most active {DASH}"),
    };
    draw_head(c, pane, sec.head, "WHEN THEY WORK", &summary);
    let b = sec.body;
    let cx = b.x + HEAT_LABEL_W;
    let cell_w = ((b.w - HEAT_LABEL_W - 23.0 * HEAT_GAP) / 24.0).max(0.0);
    let levels = if empty {
        [[0; 24]; 7]
    } else {
        heat_levels(&sum.heat)
    };
    for (w, row) in levels.iter().enumerate() {
        let y = b.y + count(w) * (HEAT_CELL_H + HEAT_GAP);
        if !visible(pane, rect(b.x, y, b.w, HEAT_CELL_H)) {
            continue;
        }
        c.text(
            rect(b.x, y, 14.0_f32.min(b.w), HEAT_CELL_H),
            DAY_LETTERS[w],
            TextStyle::Tiny,
            TEXT_SECONDARY,
            Align::Start,
        );
        if cell_w <= 0.0 {
            continue;
        }
        for (h, &level) in row.iter().enumerate() {
            c.fill_round_rect(
                rect(cx + count(h) * (cell_w + HEAT_GAP), y, cell_w, HEAT_CELL_H),
                2.0,
                HEAT[level],
            );
        }
    }

    // Hour axis.
    let axis = rect(b.x, b.y + HEAT_AXIS_Y, b.w, 14.0);
    if visible(pane, axis) && cell_w > 0.0 {
        for (k, label) in ["0", "6", "12", "18"].iter().enumerate() {
            let x = cx + count(k * 6) * (cell_w + HEAT_GAP);
            c.text(
                rect(x, axis.y, 6.0 * (cell_w + HEAT_GAP) - HEAT_GAP, axis.h),
                label,
                TextStyle::Tiny,
                TEXT_SECONDARY,
                Align::Start,
            );
        }
    }

    // Legend, right-aligned: less ■■■■■■ more.
    let legend = rect(b.x, b.y + HEAT_LEGEND_Y, b.w, 14.0);
    let less_w = c.measure("less", TextStyle::Tiny);
    let more_w = c.measure("more", TextStyle::Tiny);
    let squares_w = 6.0 * LEGEND_SQUARE + 5.0 * HEAT_GAP;
    let total = less_w + 6.0 + squares_w + 6.0 + more_w;
    if visible(pane, legend) && total <= b.w {
        let mut x = b.x + b.w - total;
        c.text(
            rect(x, legend.y, less_w, legend.h),
            "less",
            TextStyle::Tiny,
            TEXT_SECONDARY,
            Align::Start,
        );
        x += less_w + 6.0;
        for shade in HEAT {
            c.fill_round_rect(
                rect(x, legend.y + 2.0, LEGEND_SQUARE, LEGEND_SQUARE),
                2.0,
                shade,
            );
            x += LEGEND_SQUARE + HEAT_GAP;
        }
        x += 6.0 - HEAT_GAP;
        c.text(
            rect(x, legend.y, more_w, legend.h),
            "more",
            TextStyle::Tiny,
            TEXT_SECONDARY,
            Align::Start,
        );
    }
}
