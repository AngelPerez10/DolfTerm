//! TOKENS BY DAY.

use dolf_render::{Align, Canvas, TextStyle};

use super::clip::Clip;
use super::{DASH, count, draw_head, ratio, rect};
use crate::chrome::theme::{CHIP_BORDER, INPUT_BAR, OUTPUT_BAR, TEXT, TEXT_SECONDARY};
use crate::views::usage::format::format_tokens;
use crate::views::usage::layout::{Section, TOKENS_IN_H, TOKENS_LABEL_Y, TOKENS_OUT_H, visible};
use crate::views::usage::model::UsageSummary;

/// Width of the scale column left of TOKENS BY DAY.
const TOKENS_AXIS_W: f32 = 60.0;

const TOKENS_AXIS_GAP: f32 = 16.0;

pub(super) fn draw_tokens(c: &mut Clip<'_>, sec: Section, sum: &UsageSummary, empty: bool) {
    let pane = c.pane;
    let days = sum.by_day.len();
    let summary = if empty {
        DASH.to_owned()
    } else {
        format!(
            "{} of {} days with agents \u{b7} {}/day",
            sum.days_active,
            days,
            format_tokens(sum.per_day_avg)
        )
    };
    draw_head(c, pane, sec.head, "TOKENS BY DAY", &summary);
    let b = sec.body;
    if !visible(pane, b) {
        return;
    }
    let max_in = sum.by_day.iter().map(|d| d.0).max().unwrap_or(0);
    let max_out = sum.by_day.iter().map(|d| d.1).max().unwrap_or(0);
    let axis = |y: f32, h: f32| rect(b.x, b.y + y, TOKENS_AXIS_W.min(b.w), h);
    let (in_txt, out_txt) = if empty {
        (DASH.to_owned(), DASH.to_owned())
    } else {
        (format_tokens(max_in), format_tokens(max_out))
    };
    c.text(
        axis(4.0, 16.0),
        &in_txt,
        TextStyle::Small,
        TEXT,
        Align::Start,
    );
    c.text(
        axis(20.0, 16.0),
        "input",
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::Start,
    );
    let out_y = TOKENS_IN_H + 1.0 + 18.0;
    c.text(
        axis(out_y, 16.0),
        &out_txt,
        TextStyle::Small,
        TEXT,
        Align::Start,
    );
    c.text(
        axis(out_y + 16.0, 16.0),
        "output",
        TextStyle::Small,
        OUTPUT_BAR,
        Align::Start,
    );

    let cx = b.x + TOKENS_AXIS_W + TOKENS_AXIS_GAP;
    let cw = b.w - TOKENS_AXIS_W - TOKENS_AXIS_GAP;
    if cw <= 0.0 {
        return;
    }
    let base = b.y + TOKENS_IN_H;
    c.line((cx, base + 0.5), (cx + cw, base + 0.5), 1.0, CHIP_BORDER);
    let label_r = |x: f32, w: f32| rect(x, b.y + TOKENS_LABEL_Y, w.min(cw), 16.0);
    c.text(
        label_r(cx + (cw - 60.0).max(0.0), 60.0),
        "today",
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::End,
    );
    if empty || days == 0 {
        return;
    }
    if days > 1 && cw >= 200.0 {
        c.text(
            label_r(cx, 100.0),
            &format!("{} days ago", days - 1),
            TextStyle::Small,
            TEXT_SECONDARY,
            Align::Start,
        );
    }
    let slot = cw / count(days);
    let bw = if slot >= 3.0 {
        (slot * 0.6).min(34.0)
    } else {
        slot
    };
    for (i, &(input, output)) in sum.by_day.iter().enumerate() {
        let x = cx + count(i) * slot + (slot - bw) / 2.0;
        let ih = TOKENS_IN_H * ratio(input, max_in);
        if ih > 0.0 {
            c.fill_rect(rect(x, base - ih, bw, ih), INPUT_BAR);
        }
        let oh = TOKENS_OUT_H * ratio(output, max_out);
        if oh > 0.0 {
            c.fill_rect(rect(x, base + 1.0, bw, oh), OUTPUT_BAR);
        }
    }
}
