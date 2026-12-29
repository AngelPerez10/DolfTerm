//! The five headline metrics share a baseline, value size and variation position.

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};

use super::clip::Clip;
use super::{count, ratio, rect};
use crate::chrome::theme::{
    CARD_STROKE, DELTA_BG, DELTA_FG, INPUT_BAR, OUTPUT_BAR, SURFACE_2, TEXT, TEXT_SECONDARY,
    USAGE_LABEL, USAGE_MINI, USAGE_MUTED,
};
use crate::views::usage::cards::{Card, kpi_cards};
use crate::views::usage::format::format_delta;
use crate::views::usage::layout::{KPI_TWO_ROWS_MIN_W, UsageLayout};
use crate::views::usage::model::{KPIS, UsageSummary};

pub(super) fn draw_kpis(c: &mut Clip<'_>, lay: &UsageLayout, sum: &UsageSummary, empty: bool) {
    let cards = kpi_cards(sum, empty);
    let spot = pill_spot(c, &cards, &lay.kpis);
    let compact = lay.pane.w < KPI_TWO_ROWS_MIN_W;
    let size = if compact {
        TextStyle::KpiSmall
    } else {
        value_style(c, &cards, &lay.kpis)
    };
    for (i, (card, &r)) in cards.iter().zip(&lay.kpis).enumerate() {
        if c.slice(r).is_none() {
            continue;
        }
        if i > 0 && r.x > lay.kpis[i - 1].x {
            let previous = lay.kpis[i - 1];
            let x = (previous.x + previous.w + r.x) * 0.5;
            c.plot(
                rect(x.floor(), r.y + 6.0, 1.0, r.h - 12.0),
                0.0,
                CARD_STROKE,
            );
        }
        let inner = rect(r.x, r.y + 2.0, r.w, r.h - 4.0);
        let series_color = match i {
            0 => INPUT_BAR,
            1 => OUTPUT_BAR,
            _ => USAGE_MINI,
        };
        let reserved = if let Some(delta) = card.delta {
            draw_pill(c, inner, card, delta, spot)
        } else {
            0.0
        };
        let label = if spot == PillSpot::ShortLabel {
            card.short
        } else {
            card.label
        };
        let title = rect(inner.x, inner.y, (inner.w - reserved).max(0.0), 18.0);
        c.text(title, label, TextStyle::Label, USAGE_LABEL, Align::Start);
        let value_h = if compact { 27.0 } else { 40.0 };
        let number = rect(inner.x, inner.y + 19.0, inner.w, value_h);
        let value_w = c.measure(&card.value, size).min(inner.w);
        c.text(
            RectF {
                w: value_w,
                ..number
            },
            &card.value,
            size,
            TEXT,
            Align::Start,
        );
        let sub = match &card.short_sub {
            Some(short) if c.measure(&card.sub, TextStyle::Small) > inner.w => short,
            _ => &card.sub,
        };
        c.text(
            rect(inner.x, inner.y + value_h + 21.0, inner.w, 16.0),
            sub,
            TextStyle::Small,
            USAGE_MUTED,
            Align::Start,
        );
        if !empty {
            let width = (inner.w - value_w - 12.0).min(64.0);
            let mini_h = if compact { 16.0 } else { 20.0 };
            let area = rect(
                inner.x + inner.w - width,
                number.y + (number.h - mini_h) * 0.5,
                width,
                mini_h,
            );
            draw_mini_bars(c, area, &sum.mini[i], series_color);
        }
    }
}

const PILL_H: f32 = 18.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PillSpot {
    Label,
    ShortLabel,
    OwnLine,
}

fn pill_w(c: &mut Clip<'_>, delta: i32) -> f32 {
    c.measure(&format_delta(delta), TextStyle::Small) + 12.0
}

/// Keep the long labels unless the comparison needs the space.
fn pill_spot(c: &mut Clip<'_>, cards: &[Card; KPIS], places: &[RectF; KPIS]) -> PillSpot {
    let mut fits = |short: bool| {
        cards.iter().zip(places).all(|(card, &r)| {
            card.delta.is_none_or(|delta| {
                let label = if short { card.short } else { card.label };
                let width = c.measure(label, TextStyle::Label);
                let gap = if short { 8.0 } else { 32.0 };
                width + gap + pill_w(c, delta) <= r.w
            })
        })
    };
    if fits(false) {
        PillSpot::Label
    } else if fits(true) {
        PillSpot::ShortLabel
    } else {
        PillSpot::OwnLine
    }
}

/// All five values shrink together. A cut amount could read as another one.
fn value_style(c: &mut Clip<'_>, cards: &[Card; KPIS], places: &[RectF; KPIS]) -> TextStyle {
    if cards
        .iter()
        .zip(places)
        .all(|(card, &r)| c.measure(&card.value, TextStyle::Kpi) <= r.w)
    {
        TextStyle::Kpi
    } else {
        TextStyle::KpiSmall
    }
}

/// Return the room occupied on the label line.
fn draw_pill(c: &mut Clip<'_>, inner: RectF, card: &Card, delta: i32, spot: PillSpot) -> f32 {
    let w = pill_w(c, delta);
    if w > inner.w {
        return 0.0;
    }
    let own_line = spot == PillSpot::OwnLine;
    let at = if own_line {
        rect(inner.x, inner.y + inner.h - PILL_H, w, PILL_H)
    } else {
        rect(inner.x + inner.w - w, inner.y, w, PILL_H)
    };
    let (bg, fg) = if delta > 0 && card.more_is_good {
        (DELTA_BG, DELTA_FG)
    } else {
        (SURFACE_2, TEXT_SECONDARY)
    };
    c.fill_round_rect(at, 4.0, bg);
    c.text(
        at,
        &format_delta(delta),
        TextStyle::Small,
        fg,
        Align::Center,
    );
    if own_line { 0.0 } else { w + 8.0 }
}

fn draw_mini_bars(c: &mut Clip<'_>, area: RectF, series: &[u64], color: Color) {
    let max = series.iter().copied().max().unwrap_or(0);
    if max == 0 || area.w < 28.0 {
        return;
    }
    let step = area.w / count(series.len());
    let gap = (step * 0.32).min(3.0);
    for (i, &v) in series.iter().enumerate() {
        if v > 0 {
            let h = (area.h * ratio(v, max)).max(1.0);
            let x = area.x + count(i) * step + gap * 0.5;
            let bar = rect(x, area.y + area.h - h, step - gap, h);
            c.plot(bar, 1.5_f32.min(bar.w * 0.5).min(h * 0.5), color);
        }
    }
}
