//! TOKENS BY DAY.

use dolf_render::{Align, Canvas, RectF, TextStyle};

use super::clip::Clip;
use super::{count, draw_head, ratio, rect};
use crate::chrome::theme::{CARD_STROKE, INPUT_BAR, OUTPUT_BAR, TEXT, USAGE_AXIS, USAGE_MUTED};
use crate::views::usage::layout::{
    Section, TOKENS_BODY_H, TOKENS_IN_H, TOKENS_LABEL_Y, TOKENS_OUT_H, visible,
};
use crate::views::usage::model::UsageSummary;
use crate::views::usage::texts;

/// Width of the scale column left of TOKENS BY DAY.
const TOKENS_AXIS_W: f32 = 52.0;
const TOKENS_AXIS_GAP: f32 = 6.0;

pub(super) fn draw_tokens(c: &mut Clip<'_>, sec: Section, sum: &UsageSummary, empty: bool) {
    let days = sum.by_day.len();
    draw_head(
        c,
        sec.head,
        texts::TOKENS,
        &texts::tokens_summary(sum, empty),
    );
    let b = sec.body;
    if c.slice(b).is_none() {
        return;
    }
    let max_in = sum.by_day.iter().map(|d| d.0).max().unwrap_or(0);
    let max_out = sum.by_day.iter().map(|d| d.1).max().unwrap_or(0);
    let axis = |y: f32, h: f32| rect(b.x, b.y + y, TOKENS_AXIS_W.min(b.w), h);
    let [in_txt, out_txt] = texts::peaks(sum, empty);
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
        INPUT_BAR,
        Align::Start,
    );
    let extra = b.h - TOKENS_BODY_H;
    let input_extra = (extra * 0.64).round();
    let input_h = TOKENS_IN_H + input_extra;
    let output_h = TOKENS_OUT_H + extra - input_extra;
    let out_y = input_h + 1.0 + output_h - 32.0;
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
    let base = b.y + input_h;
    for y in [b.y, b.y + input_h / 2.0, base + output_h + 1.0] {
        c.line((cx, y + 0.5), (cx + cw, y + 0.5), 1.0, CARD_STROKE);
    }
    c.line((cx, base + 0.5), (cx + cw, base + 0.5), 1.0, USAGE_AXIS);
    let label_r = |x: f32, w: f32| rect(x, b.y + TOKENS_LABEL_Y + extra, w.min(cw), 16.0);
    c.text(
        label_r(cx + (cw - 60.0).max(0.0), 60.0),
        "today",
        TextStyle::Small,
        USAGE_MUTED,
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
            USAGE_MUTED,
            Align::Start,
        );
    }
    let slot = cw / count(days);
    let bw = if slot >= 3.0 {
        (slot * 0.50).min(44.0)
    } else {
        slot
    };
    for (i, &(input, output)) in sum.by_day.iter().enumerate() {
        let x = cx + count(i) * slot + (slot - bw) / 2.0;
        let ih = input_h * ratio(input, max_in);
        let oh = output_h * ratio(output, max_out);
        bar(c, rect(x, base - ih, bw, ih), true);
        bar(c, rect(x, base + 1.0, bw, oh), false);
    }
}

/// Only the outer end is rounded. The two series meet the baseline at a flat edge.
fn bar(c: &mut Clip<'_>, r: RectF, input: bool) {
    if r.h <= 0.0 {
        return;
    }
    let color = if input { INPUT_BAR } else { OUTPUT_BAR };
    let radius = 4.0_f32.min(r.w / 5.0).min(r.h / 2.0);
    if radius < 1.0 || !visible(c.pane, r) {
        c.plot(r, 0.0, color);
    } else {
        c.plot(r, radius, color);
        let y = if input { r.y + r.h - radius } else { r.y };
        c.plot(rect(r.x, y, r.w, radius), 0.0, color);
    }
}
