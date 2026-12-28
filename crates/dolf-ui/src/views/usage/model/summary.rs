//! From the records to what the view shows.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use super::{
    Cost, KPIS, Kpi, PROVIDERS, Provider, Range, UsageData, UsageLine, UsageRecord, UsageSummary,
};
use crate::views::usage::format::div_round;

/// Most mini-bars a KPI card shows.
const MAX_MINI_BARS: usize = 30;

/// Variation of `cur` against `prev` in percent, rounded, clamped to the `i32` range.
pub(super) fn delta_pct(cur: u64, prev: u64) -> Option<i32> {
    if prev == 0 {
        return None;
    }
    let diff = i128::from(cur) - i128::from(prev);
    let prev = i128::from(prev);
    let half = if diff < 0 { -prev } else { prev };
    let pct = (diff * 200 + half) / (2 * prev);
    Some(i32::try_from(pct).unwrap_or(if pct < 0 { i32::MIN } else { i32::MAX }))
}

#[derive(Default, Clone, Copy)]
struct Totals {
    input: u64,
    cached: u64,
    output: u64,
    turns: u64,
    tasks: u64,
    ms: u64,
    cost: u64,
    unpriced: u64,
}

impl Totals {
    fn add(&mut self, r: &UsageRecord) {
        self.input = self.input.saturating_add(r.input);
        self.cached = self.cached.saturating_add(r.cached_input);
        self.output = self.output.saturating_add(r.output);
        self.turns = self.turns.saturating_add(u64::from(r.turns));
        self.tasks = self.tasks.saturating_add(u64::from(r.tasks));
        self.ms = self.ms.saturating_add(r.ms);
        self.cost = self.cost.saturating_add(r.cost_nano);
        self.unpriced = self.unpriced.saturating_add(u64::from(r.unpriced));
    }

    fn line(self, id: usize) -> UsageLine {
        UsageLine {
            id,
            input: self.input,
            output: self.output,
            cost: Cost {
                nano: self.cost,
                unpriced: self.unpriced,
            },
            tasks: self.tasks,
            ms: self.ms,
        }
    }
}

/// The days of the period, and what each of them and each hour had.
struct Calendar {
    /// Input and output, oldest day first.
    by_day: Vec<(u64, u64)>,
    /// Days per mini-bar.
    group: usize,
    mini: [Vec<u64>; KPIS],
    heat: [[u64; 24]; 7],
    /// The agents at work in each hour of each day (counted back from today).
    at_work: BTreeMap<(u16, u8), BTreeSet<usize>>,
}

impl Calendar {
    fn new(days: usize) -> Self {
        let group = days.div_ceil(MAX_MINI_BARS).max(1);
        Self {
            by_day: vec![(0, 0); days],
            group,
            mini: std::array::from_fn(|_| vec![0; days.div_ceil(group)]),
            heat: [[0; 24]; 7],
            at_work: BTreeMap::new(),
        }
    }

    fn add(&mut self, r: &UsageRecord) {
        let hour = self.at_work.entry((r.days_ago, r.hour)).or_default();
        hour.insert(r.agent);
        let cell = &mut self.heat[usize::from(r.weekday)][usize::from(r.hour)];
        *cell = cell.saturating_add(r.input.saturating_add(r.output));
        // The newest day and the newest bar are the last ones.
        let ago = usize::from(r.days_ago);
        if let Some(day) = self.by_day.iter_mut().nth_back(ago) {
            day.0 = day.0.saturating_add(r.input);
            day.1 = day.1.saturating_add(r.output);
        }
        let values = [r.input, r.output, r.cost_nano, u64::from(r.tasks), r.ms];
        for (series, v) in self.mini.iter_mut().zip(values) {
            if let Some(bar) = series.iter_mut().nth_back(ago / self.group) {
                *bar = bar.saturating_add(v);
            }
        }
    }

    fn days_active(&self) -> u32 {
        // In order, so the hours of a day are together.
        let mut days: Vec<u16> = self.at_work.keys().map(|&(day, _)| day).collect();
        days.dedup();
        u32::try_from(days.len()).unwrap_or(u32::MAX)
    }

    fn per_day_avg(&self) -> u64 {
        let tokens = |&(i, o): &(u64, u64)| u128::from(i) + u128::from(o);
        let sum: u128 = self.by_day.iter().map(tokens).sum();
        let avg = sum.checked_div(u128::from(self.days_active()));
        u64::try_from(avg.unwrap_or(0)).unwrap_or(u64::MAX)
    }

    fn max_concurrent(&self) -> u32 {
        let most = self.at_work.values().map(BTreeSet::len).max();
        u32::try_from(most.unwrap_or(0)).unwrap_or(u32::MAX)
    }

    /// The first of the hottest cells.
    fn busiest(&self) -> Option<(u8, u8)> {
        let hours = (0_u8..).zip(&self.heat);
        let cells = hours.flat_map(|(w, row)| (0_u8..).zip(row).map(move |(h, &v)| (v, w, h)));
        cells
            .filter(|&(v, ..)| v > 0)
            .min_by_key(|&(v, w, h)| (Reverse(v), w, h))
            .map(|(_, w, h)| (w, h))
    }
}

/// Every total of `key`, most input first.
fn ranking(records: &[&UsageRecord], key: fn(&UsageRecord) -> usize) -> Vec<UsageLine> {
    let mut totals: BTreeMap<usize, Totals> = BTreeMap::new();
    for r in records {
        totals.entry(key(r)).or_default().add(r);
    }
    let mut lines: Vec<UsageLine> = totals.into_iter().map(|(id, t)| t.line(id)).collect();
    lines.sort_by_key(|l| (Reverse(l.input), l.id));
    lines
}

/// The part of the tokens of each provider, per mille.
fn provider_shares(models: &[UsageLine], d: &UsageData) -> [(Provider, u32); 4] {
    let tokens = PROVIDERS.map(|p| {
        let own = models.iter().filter(|m| d.models[m.id].1 == p);
        own.map(|m| u128::from(m.input) + u128::from(m.output))
            .sum::<u128>()
    });
    let all: u128 = tokens.iter().sum();
    std::array::from_fn(|i| {
        let share = (tokens[i] * 1000).checked_div(all).unwrap_or(0);
        (PROVIDERS[i], u32::try_from(share).unwrap_or(1000))
    })
}

fn total<'a>(records: impl IntoIterator<Item = &'a UsageRecord>) -> Totals {
    let mut t = Totals::default();
    for r in records {
        t.add(r);
    }
    t
}

/// Summarises `d` over `range`, optionally only for the agent index `agent`.
#[must_use]
pub fn summarize(d: &UsageData, range: Range, agent: Option<usize>) -> UsageSummary {
    let wanted = |a: usize| a < d.agents.len() && agent.is_none_or(|only| only == a);
    let usable = d
        .records
        .iter()
        .filter(|r| r.weekday <= 6 && r.hour <= 23 && r.model < d.models.len() && wanted(r.agent));
    let window = range.days().map(u32::from);
    let cur: Vec<&UsageRecord> = usable
        .clone()
        .filter(|r| window.is_none_or(|n| u32::from(r.days_ago) < n))
        .collect();
    let sum = total(cur.iter().copied());
    let before = window.map(|n| {
        let previous = n..n.saturating_mul(2);
        total(usable.filter(|r| previous.contains(&u32::from(r.days_ago))))
    });
    let kpi = |of: fn(&Totals) -> u64| Kpi {
        value: of(&sum),
        delta_pct: before.and_then(|b| delta_pct(of(&sum), of(&b))),
    };

    // The days of the range or, for `All`, back to the oldest record.
    let oldest = || cur.iter().map(|r| usize::from(r.days_ago) + 1).max();
    let mut calendar = Calendar::new(range.days().map(usize::from).or_else(oldest).unwrap_or(0));
    for r in &cur {
        calendar.add(r);
    }

    let models = ranking(&cur, |r| r.model);
    let cache_pct = div_round(u128::from(sum.cached) * 100, u128::from(sum.input));
    let per_turn_x10 = div_round(u128::from(sum.output) * 10, u128::from(sum.turns));
    UsageSummary {
        input: kpi(|t| t.input),
        output: kpi(|t| t.output),
        tasks: kpi(|t| t.tasks),
        agent_ms: kpi(|t| t.ms),
        cost: kpi(|t| t.cost),
        unpriced: sum.unpriced,
        cache_pct: u32::try_from(cache_pct.min(100)).unwrap_or(100),
        output_per_turn_x10: u64::try_from(per_turn_x10).unwrap_or(u64::MAX),
        turns: sum.turns,
        max_concurrent: calendar.max_concurrent(),
        days_active: calendar.days_active(),
        per_day_avg: calendar.per_day_avg(),
        busiest: calendar.busiest(),
        mini: calendar.mini,
        by_day: calendar.by_day,
        heat: calendar.heat,
        providers: provider_shares(&models, d),
        models,
        agents: ranking(&cur, |r| r.agent),
        limits: (0..d.limits.len())
            .filter(|&i| wanted(d.limits[i].agent))
            .collect(),
    }
}
