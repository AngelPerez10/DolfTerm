//! From the records to what the view shows.

use std::collections::{BTreeMap, BTreeSet};

use super::{Cost, KPIS, Kpi, PROVIDERS, Range, UsageData, UsageLine, UsageRecord, UsageSummary};

/// Most mini-bars a KPI card shows.
const MAX_MINI_BARS: usize = 30;

fn div_round(n: u128, d: u128) -> u128 {
    (n + d / 2).checked_div(d).unwrap_or(0)
}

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

/// Summarises `d` over `range`, optionally only for the agent index `agent`.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn summarize(d: &UsageData, range: Range, agent: Option<usize>) -> UsageSummary {
    let valid = |r: &&UsageRecord| {
        r.weekday <= 6
            && r.hour <= 23
            && r.agent < d.agents.len()
            && r.model < d.models.len()
            && agent.is_none_or(|a| a == r.agent)
    };
    let usable: Vec<&UsageRecord> = d.records.iter().filter(valid).collect();
    let window = range.days().map(u32::from);
    let cur: Vec<&UsageRecord> = usable
        .iter()
        .copied()
        .filter(|r| window.is_none_or(|n| u32::from(r.days_ago) < n))
        .collect();

    let mut total = Totals::default();
    for r in &cur {
        total.add(r);
    }
    let prev = window.map(|n| {
        let mut t = Totals::default();
        for r in usable.iter().filter(|r| {
            let a = u32::from(r.days_ago);
            a >= n && a < n.saturating_mul(2)
        }) {
            t.add(r);
        }
        t
    });
    let kpi = |value: u64, before: fn(&Totals) -> u64| Kpi {
        value,
        delta_pct: prev.and_then(|p| delta_pct(value, before(&p))),
    };

    // Days covered: the range, or for `All` back to the oldest record.
    let days = window.map_or_else(
        || {
            cur.iter()
                .map(|r| usize::from(r.days_ago) + 1)
                .max()
                .unwrap_or(0)
        },
        |n| n as usize,
    );
    let group = days.div_ceil(MAX_MINI_BARS).max(1);
    let bars = days.div_ceil(group);

    let mut by_day = vec![(0_u64, 0_u64); days];
    let mut mini: [Vec<u64>; KPIS] = std::array::from_fn(|_| vec![0_u64; bars]);
    let mut heat = [[0_u64; 24]; 7];
    let mut active = BTreeSet::new();
    let mut models: BTreeMap<usize, Totals> = BTreeMap::new();
    let mut agents: BTreeMap<usize, Totals> = BTreeMap::new();
    let mut provider_tokens = [0_u128; 4];
    let mut together: BTreeMap<(u16, u8), BTreeSet<usize>> = BTreeMap::new();

    for r in &cur {
        let ago = usize::from(r.days_ago);
        let tokens = r.input.saturating_add(r.output);
        active.insert(r.days_ago);
        together
            .entry((r.days_ago, r.hour))
            .or_default()
            .insert(r.agent);
        if let Some(day) = days.checked_sub(1 + ago).and_then(|i| by_day.get_mut(i)) {
            day.0 = day.0.saturating_add(r.input);
            day.1 = day.1.saturating_add(r.output);
        }
        if let Some(bar) = bars.checked_sub(1 + ago / group) {
            let values = [r.input, r.output, r.cost_nano, u64::from(r.tasks), r.ms];
            for (series, v) in mini.iter_mut().zip(values) {
                if let Some(slot) = series.get_mut(bar) {
                    *slot = slot.saturating_add(v);
                }
            }
        }
        let cell = &mut heat[usize::from(r.weekday)][usize::from(r.hour)];
        *cell = cell.saturating_add(tokens);
        models.entry(r.model).or_default().add(r);
        agents.entry(r.agent).or_default().add(r);
        if let Some((_, p)) = d.models.get(r.model)
            && let Some(i) = PROVIDERS.iter().position(|x| x == p)
        {
            provider_tokens[i] += u128::from(tokens);
        }
    }

    let mut busiest = None;
    let mut best = 0_u64;
    for (w, row) in heat.iter().enumerate() {
        for (h, &v) in row.iter().enumerate() {
            if v > best {
                best = v;
                busiest = u8::try_from(w).ok().zip(u8::try_from(h).ok());
            }
        }
    }

    let sorted = |map: BTreeMap<usize, Totals>| {
        let mut v: Vec<UsageLine> = map.into_iter().map(|(id, t)| t.line(id)).collect();
        v.sort_by_key(|l| (std::cmp::Reverse(l.input), l.id));
        v
    };

    let all_tokens: u128 = provider_tokens.iter().sum();
    let providers = std::array::from_fn(|i| {
        let share = (provider_tokens[i] * 1000)
            .checked_div(all_tokens)
            .unwrap_or(0);
        (PROVIDERS[i], u32::try_from(share).unwrap_or(1000))
    });

    let days_active = u32::try_from(active.len()).unwrap_or(u32::MAX);
    let per_day_avg = if active.is_empty() {
        0
    } else {
        let sum: u128 = by_day
            .iter()
            .map(|&(i, o)| u128::from(i) + u128::from(o))
            .sum();
        u64::try_from(sum / u128::from(days_active)).unwrap_or(u64::MAX)
    };
    let cache_pct = if total.input == 0 {
        0
    } else {
        let pct = div_round(u128::from(total.cached) * 100, u128::from(total.input));
        u32::try_from(pct.min(100)).unwrap_or(100)
    };
    let output_per_turn_x10 = if total.turns == 0 {
        0
    } else {
        let v = div_round(u128::from(total.output) * 10, u128::from(total.turns));
        u64::try_from(v).unwrap_or(u64::MAX)
    };

    UsageSummary {
        input: kpi(total.input, |t| t.input),
        output: kpi(total.output, |t| t.output),
        tasks: kpi(total.tasks, |t| t.tasks),
        agent_ms: kpi(total.ms, |t| t.ms),
        cost: kpi(total.cost, |t| t.cost),
        unpriced: total.unpriced,
        cache_pct,
        output_per_turn_x10,
        turns: total.turns,
        max_concurrent: u32::try_from(together.values().map(BTreeSet::len).max().unwrap_or(0))
            .unwrap_or(u32::MAX),
        mini,
        by_day,
        days_active,
        per_day_avg,
        heat,
        busiest,
        models: sorted(models),
        providers,
        agents: sorted(agents),
        limits: (0..d.limits.len())
            .filter(|&i| {
                let of = d.limits[i].agent;
                of < d.agents.len() && agent.is_none_or(|a| a == of)
            })
            .collect(),
    }
}
