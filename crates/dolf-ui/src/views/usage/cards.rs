//! What the headline cards say.

use super::format::{format_cost, format_count, format_duration, format_tokens};
use super::model::{Cost, KPIS, UsageSummary};
use super::texts::DASH;

/// What a KPI card says.
pub(super) struct Card {
    pub(super) label: &'static str,
    /// The label of a narrow card; the sections below use the same words.
    pub(super) short: &'static str,
    pub(super) value: String,
    pub(super) sub: String,
    /// What a narrow card says instead of `sub`, if that is long.
    pub(super) short_sub: Option<String>,
    pub(super) delta: Option<i32>,
    /// Whether more is good news, which makes the variation green.
    pub(super) more_is_good: bool,
}

/// The cards, left to right; with `empty` each says only its label and a dash.
pub(super) fn kpi_cards(sum: &UsageSummary, empty: bool) -> [Card; KPIS] {
    let cards = with_data(sum);
    if !empty {
        return cards;
    }
    cards.map(|card| Card {
        value: DASH.to_owned(),
        sub: DASH.to_owned(),
        short_sub: None,
        delta: None,
        ..card
    })
}

fn with_data(sum: &UsageSummary) -> [Card; KPIS] {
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
