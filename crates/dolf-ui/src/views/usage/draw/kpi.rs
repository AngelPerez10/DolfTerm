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
    /// The label of a narrow card; the sections below use the same words.
    short: &'static str,
    value: String,
    sub: String,
    /// What a narrow card says instead of `sub`, if that is long.
    short_sub: Option<String>,
    delta: Option<i32>,
    /// Whether more is good news, which makes the variation green.
    more_is_good: bool,
}

impl Card {
    fn label_at(&self, spot: PillSpot) -> &'static str {
        if spot == PillSpot::ShortLabel {
            self.short
        } else {
            self.label
        }
    }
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
    let card = |(label, short), value, sub, delta| Card {
        label,
        short,
        value,
        sub,
        short_sub: None,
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
            ("INPUT TOKENS", "INPUT"),
            format_tokens(sum.input.value),
            format!("{}% from cache", sum.cache_pct),
            sum.input.delta_pct,
        ),
        card(
            ("OUTPUT TOKENS", "OUTPUT"),
            format_tokens(sum.output.value),
            per_turn,
            sum.output.delta_pct,
        ),
        Card {
            short_sub: (sum.unpriced > 0)
                .then(|| format!("{} unpriced", format_count(sum.unpriced))),
            more_is_good: false,
            ..card(
                ("EST. COST", "EST. COST"),
                format_cost(cost),
                cost_note,
                sum.cost.delta_pct,
            )
        },
        card(
            ("TASKS", "TASKS"),
            format_count(sum.tasks.value),
            format!("{} turns", format_count(sum.turns)),
            sum.tasks.delta_pct,
        ),
        card(
            ("AGENT TIME", "AGENT TIME"),
            format_duration(sum.agent_ms.value),
            format!("up to {} at once", sum.max_concurrent),
            sum.agent_ms.delta_pct,
        ),
    ]
}

pub(super) fn draw_kpis(c: &mut Clip<'_>, lay: &UsageLayout, sum: &UsageSummary, empty: bool) {
    let mut cards = kpi_cards(sum);
    if empty {
        for card in &mut cards {
            DASH.clone_into(&mut card.value);
            DASH.clone_into(&mut card.sub);
            card.short_sub = None;
            card.delta = None;
        }
    }
    let spot = pill_spot(c, &cards, &lay.kpis);
    let size = value_style(c, &cards, &lay.kpis);
    for ((card, &r), series) in cards.iter().zip(&lay.kpis).zip(&sum.mini) {
        if !visible(lay.pane, r) {
            continue;
        }
        draw_kpi_card(c, r, card, spot, size);
        if !empty {
            draw_mini_bars(c, r, spot, series);
        }
    }
}

const PILL_H: f32 = 18.0;

/// Where the variation pill goes; the same in every card, so the eye finds it.
#[derive(Clone, Copy, PartialEq)]
enum PillSpot {
    /// Right of the label.
    Label,
    /// Right of the label, in its short form.
    ShortLabel,
    /// On a line of its own under the subtitle.
    OwnLine,
}

/// Top of the pill, inside the card, on a line of its own.
const PILL_OWN_LINE_Y: f32 = 78.0;

/// What of the card `r` its texts may take.
fn inner(r: RectF) -> RectF {
    rect(
        r.x + 16.0,
        r.y + 14.0,
        (r.w - 32.0).max(0.0),
        (r.h - 28.0).max(0.0),
    )
}

fn pill_w(c: &mut Clip<'_>, delta: i32) -> f32 {
    c.measure(&format_delta(delta), TextStyle::Small) + 12.0
}

/// The first spot with room in every card. A label is never cut to make room for the pill.
fn pill_spot(c: &mut Clip<'_>, cards: &[Card; KPIS], places: &[RectF; KPIS]) -> PillSpot {
    let mut fits = |spot: PillSpot| {
        cards.iter().zip(places).all(|(card, &r)| {
            card.delta.is_none_or(|delta| {
                let label = c.measure(card.label_at(spot), TextStyle::Label);
                label + 8.0 + pill_w(c, delta) <= inner(r).w
            })
        })
    };
    if fits(PillSpot::Label) {
        PillSpot::Label
    } else if fits(PillSpot::ShortLabel) {
        PillSpot::ShortLabel
    } else {
        PillSpot::OwnLine
    }
}

/// The size of the values, the same in every card: the large one if they all fit. An amount cut
/// short would read as another one.
fn value_style(c: &mut Clip<'_>, cards: &[Card; KPIS], places: &[RectF; KPIS]) -> TextStyle {
    let fits = cards
        .iter()
        .zip(places)
        .all(|(card, &r)| c.measure(&card.value, TextStyle::Kpi) <= inner(r).w);
    if fits {
        TextStyle::Kpi
    } else {
        TextStyle::KpiSmall
    }
}

/// The variation pill: green when up, neutral grey when flat or down and for a cost.
fn draw_pill(c: &mut Clip<'_>, inner: RectF, card: &Card, delta: i32, spot: PillSpot) {
    let w = pill_w(c, delta);
    if w > inner.w {
        return;
    }
    let at = if spot == PillSpot::OwnLine {
        rect(inner.x, inner.y + PILL_OWN_LINE_Y, w, PILL_H)
    } else {
        rect(inner.x + inner.w - w, inner.y, w, PILL_H)
    };
    let (bg, fg) = if delta > 0 && card.more_is_good {
        (DELTA_BG, DELTA_FG)
    } else {
        (SURFACE_2, TEXT_SECONDARY)
    };
    c.fill_round_rect(at, 4.0, bg);
    let text = format_delta(delta);
    c.text(at, &text, TextStyle::Small, fg, Align::Center);
}

/// A KPI card without its mini-bars.
fn draw_kpi_card(c: &mut Clip<'_>, r: RectF, card: &Card, spot: PillSpot, size: TextStyle) {
    c.fill_round_rect(r, CARD_RADIUS, CARD_BG);
    c.stroke_round_rect(r, CARD_RADIUS, 1.0, CARD_STROKE);
    let inner = inner(r);
    if let Some(delta) = card.delta {
        draw_pill(c, inner, card, delta, spot);
    }
    let label = card.label_at(spot);
    let sub = match &card.short_sub {
        Some(short) if c.measure(&card.sub, TextStyle::Small) > inner.w => short,
        _ => &card.sub,
    };
    let rows = [
        (0.0, 18.0, label, TextStyle::Label, TEXT_SECONDARY),
        (20.0, 40.0, card.value.as_str(), size, TEXT),
        (60.0, 16.0, sub, TextStyle::Small, TEXT_SECONDARY),
    ];
    for (dy, h, s, style, color) in rows {
        // Only as wide as the text, so the pill beside it is never covered.
        let w = c.measure(s, style).min(inner.w);
        let at = rect(inner.x, inner.y + dy, w, h);
        c.text(at, s, style, color, Align::Start);
    }
    let base = inner.y + inner.h - 0.5;
    c.line((inner.x, base), (inner.x + inner.w, base), 1.0, SURFACE_3);
}

/// The mini-bars of the card `r`, down to its baseline and clear of the pill.
fn draw_mini_bars(c: &mut Clip<'_>, r: RectF, spot: PillSpot, series: &[u64]) {
    let max = series.iter().copied().max().unwrap_or(0);
    if series.is_empty() || max == 0 {
        return;
    }
    let base = r.y + r.h - 14.0;
    let top = if spot == PillSpot::OwnLine {
        inner(r).y + PILL_OWN_LINE_Y + PILL_H + 4.0
    } else {
        base - 31.0
    };
    let area = rect(
        r.x + 22.0,
        top,
        (r.w - 44.0).max(0.0),
        (base - 1.0 - top).max(0.0),
    );
    let step = area.w / count(series.len());
    let gap = (step * 0.3).min(10.0);
    for (j, &v) in series.iter().enumerate() {
        let h = area.h * ratio(v, max);
        if h > 0.0 {
            c.fill_round_rect(
                rect(
                    area.x + count(j) * step + gap / 2.0,
                    area.y + area.h - h,
                    step - gap,
                    h,
                ),
                2.0,
                MINI_BAR,
            );
        }
    }
}
