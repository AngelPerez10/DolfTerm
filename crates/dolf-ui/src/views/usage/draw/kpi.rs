//! The headline cards.

use dolf_render::{Align, Canvas, RectF, TextStyle};

use super::clip::Clip;
use super::{DASH, count, ratio, rect};
use crate::chrome::theme::{
    CARD_BG, CARD_STROKE, DELTA_BG, DELTA_FG, MINI_BAR, SURFACE_2, SURFACE_3, TEXT, TEXT_SECONDARY,
};
use crate::views::usage::format::{
    format_cost, format_count, format_delta, format_duration, format_tokens,
};
use crate::views::usage::layout::{UsageLayout, visible};
use crate::views::usage::model::{Cost, KPIS, UsageSummary};

const CARD_RADIUS: f32 = 10.0;

/// What a KPI card says.
struct Card {
    label: &'static str,
    value: String,
    sub: String,
    delta: Option<i32>,
    /// Whether more is good news, which makes the variation green.
    more_is_good: bool,
}

fn kpi_cards(sum: &UsageSummary) -> [Card; KPIS] {
    let x10 = sum.output_per_turn_x10;
    let per_turn = if x10 < 10_000 {
        format!("{}.{} per turn", x10 / 10, x10 % 10)
    } else {
        format!(
            "{} per turn",
            format_tokens(x10 / 10 + u64::from(x10 % 10 >= 5))
        )
    };
    let card = |label, value, sub, delta| Card {
        label,
        value,
        sub,
        delta,
        more_is_good: true,
    };
    let cost = Cost {
        nano: sum.cost.value,
        unpriced: sum.unpriced,
    };
    let cost_note = match sum.unpriced {
        0 => "at API list prices".to_owned(),
        1 => "1 turn has no price".to_owned(),
        n => format!("{} turns have no price", format_count(n)),
    };
    [
        card(
            "INPUT TOKENS",
            format_tokens(sum.input.value),
            format!("{}% from cache", sum.cache_pct),
            sum.input.delta_pct,
        ),
        card(
            "OUTPUT TOKENS",
            format_tokens(sum.output.value),
            per_turn,
            sum.output.delta_pct,
        ),
        Card {
            more_is_good: false,
            ..card(
                "EST. COST",
                format_cost(cost),
                cost_note,
                sum.cost.delta_pct,
            )
        },
        card(
            "TASKS",
            format_count(sum.tasks.value),
            format!("{} turns", format_count(sum.turns)),
            sum.tasks.delta_pct,
        ),
        card(
            "AGENT TIME",
            format_duration(sum.agent_ms.value),
            format!("up to {} at once", sum.max_concurrent),
            sum.agent_ms.delta_pct,
        ),
    ]
}

pub(super) fn draw_kpis(c: &mut Clip<'_>, lay: &UsageLayout, sum: &UsageSummary, empty: bool) {
    for ((mut card, &r), series) in kpi_cards(sum).into_iter().zip(&lay.kpis).zip(&sum.mini) {
        if !visible(lay.pane, r) {
            continue;
        }
        if empty {
            DASH.clone_into(&mut card.value);
            DASH.clone_into(&mut card.sub);
            card.delta = None;
        }
        let bars_top = draw_kpi_card(c, r, &card);
        if !empty {
            draw_mini_bars(c, r, bars_top, series);
        }
    }
}

const PILL_H: f32 = 18.0;

/// Top of the pill, inside the card, when it takes a line of its own under the subtitle.
const PILL_OWN_LINE_Y: f32 = 78.0;

/// Where the variation pill of a card goes: right of the label, else of the value, else of
/// the subtitle, else on a line of its own under the subtitle (narrow cards). The label is
/// never cut to make room for the pill.
fn place_pill(c: &mut Clip<'_>, inner: RectF, texts: [(&str, TextStyle); 3], w: f32) -> RectF {
    let rows = [(0.0, 18.0), (20.0, 40.0), (60.0, 16.0)];
    for ((s, style), (dy, h)) in texts.into_iter().zip(rows) {
        if c.measure(s, style) + 8.0 + w <= inner.w {
            return rect(
                inner.x + inner.w - w,
                inner.y + dy + (h - PILL_H) / 2.0,
                w,
                PILL_H,
            );
        }
    }
    rect(inner.x, inner.y + PILL_OWN_LINE_Y, w, PILL_H)
}

/// A KPI card without its mini-bars; returns the top of the room left for them.
fn draw_kpi_card(c: &mut Clip<'_>, r: RectF, card: &Card) -> f32 {
    let (label, value, sub) = (card.label, card.value.as_str(), card.sub.as_str());
    c.fill_round_rect(r, CARD_RADIUS, CARD_BG);
    c.stroke_round_rect(r, CARD_RADIUS, 1.0, CARD_STROKE);
    let inner = rect(r.x + 16.0, r.y + 14.0, (r.w - 32.0).max(0.0), r.h - 28.0);
    let base = inner.y + inner.h;
    let mut bars_top = base - 31.0;
    // Variation pill: green when up, neutral grey when flat or down and for a cost.
    if let Some(p) = card.delta {
        let txt = format_delta(p);
        let w = c.measure(&txt, TextStyle::Small) + 12.0;
        if w <= inner.w {
            let texts = [
                (label, TextStyle::Label),
                (value, TextStyle::Kpi),
                (sub, TextStyle::Small),
            ];
            let pr = place_pill(c, inner, texts, w);
            if pr.y >= inner.y + PILL_OWN_LINE_Y {
                bars_top = pr.y + PILL_H + 4.0;
            }
            let (bg, fg) = if p > 0 && card.more_is_good {
                (DELTA_BG, DELTA_FG)
            } else {
                (SURFACE_2, TEXT_SECONDARY)
            };
            c.fill_round_rect(pr, 4.0, bg);
            c.text(pr, &txt, TextStyle::Small, fg, Align::Center);
        }
    }
    let rows = [
        (0.0, 18.0, label, TextStyle::Label, TEXT_SECONDARY),
        (20.0, 40.0, value, TextStyle::Kpi, TEXT),
        (60.0, 16.0, sub, TextStyle::Small, TEXT_SECONDARY),
    ];
    for (dy, h, s, style, color) in rows {
        // Only as wide as the text, so the pill beside it is never covered.
        let w = c.measure(s, style).min(inner.w);
        c.text(
            rect(inner.x, inner.y + dy, w, h),
            s,
            style,
            color,
            Align::Start,
        );
    }
    c.line(
        (inner.x, base - 0.5),
        (inner.x + inner.w, base - 0.5),
        1.0,
        SURFACE_3,
    );
    bars_top
}

/// The mini-bars of the card `r`, from `top` down to its baseline.
fn draw_mini_bars(c: &mut Clip<'_>, r: RectF, top: f32, series: &[u64]) {
    let max = series.iter().copied().max().unwrap_or(0);
    if series.is_empty() || max == 0 {
        return;
    }
    let base = r.y + r.h - 14.0;
    let area = rect(
        r.x + 22.0,
        top,
        (r.w - 44.0).max(0.0),
        (base - 1.0 - top).max(0.0),
    );
    let slot = area.w / count(series.len());
    let gap = (slot * 0.3).min(10.0);
    for (j, &v) in series.iter().enumerate() {
        let h = area.h * ratio(v, max);
        if h > 0.0 {
            c.fill_round_rect(
                rect(
                    area.x + count(j) * slot + gap / 2.0,
                    area.y + area.h - h,
                    slot - gap,
                    h,
                ),
                2.0,
                MINI_BAR,
            );
        }
    }
}
