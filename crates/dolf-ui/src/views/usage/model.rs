//! Usage records and the summaries derived from them.

use std::collections::{BTreeMap, BTreeSet};

use dolf_render::LogoId;

/// The company behind a model; picks its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAi,
    Google,
    Other,
}

/// Every provider, in the order `UsageSummary::providers` lists them.
const PROVIDERS: [Provider; 4] = [
    Provider::Anthropic,
    Provider::OpenAi,
    Provider::Google,
    Provider::Other,
];

/// What Agent usage shows: the agents, the models and one record per slice of activity.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UsageData {
    pub agents: Vec<(String, LogoId)>,
    pub models: Vec<(String, Provider)>,
    pub records: Vec<UsageRecord>,
    pub limits: Vec<UsageLimit>,
}

/// How much of a plan's window an agent has spent, already in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageLimit {
    /// Index into `UsageData::agents`.
    pub agent: usize,
    /// Which window: "5 hours", "weekly".
    pub window: String,
    /// Spent, in thousandths; it can go over 1000.
    pub used_permille: u32,
    /// When it starts again: "Sun 14:05".
    pub resets: String,
}

/// Activity of one agent with one model during one hour of one day.
///
/// A record whose `weekday` is above 6, `hour` above 23 or `agent`/`model` outside the lists of
/// its `UsageData` is ignored by `summarize`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageRecord {
    /// 0 is today.
    pub days_ago: u16,
    /// 0 is Monday.
    pub weekday: u8,
    pub hour: u8,
    pub agent: usize,
    pub model: usize,
    pub input: u64,
    pub cached_input: u64,
    pub output: u64,
    pub turns: u32,
    pub tasks: u32,
    pub ms: u64,
    /// Estimated cost of the turns whose model has a known price, in billionths of a dollar.
    pub cost_nano: u64,
    /// Turns of a model without a known price, left out of `cost_nano`.
    pub unpriced: u32,
}

/// The period the view covers, counted back from today.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Range {
    Days7,
    Days30,
    Days90,
    All,
}

impl Range {
    /// Length in days; `None` for `All`.
    #[must_use]
    pub fn days(self) -> Option<u16> {
        match self {
            Range::Days7 => Some(7),
            Range::Days30 => Some(30),
            Range::Days90 => Some(90),
            Range::All => None,
        }
    }
}

/// A headline number and its variation against the previous period of the same length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kpi {
    pub value: u64,
    /// `None` for `Range::All` or when the previous period had none.
    pub delta_pct: Option<i32>,
}

/// An estimated cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    /// Of the turns with a known price, in billionths of a dollar.
    pub nano: u64,
    /// Turns without one.
    pub unpriced: u64,
}

/// A row of MODELS or AGENTS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UsageLine {
    /// Index into `UsageData::models` or `UsageData::agents`.
    pub id: usize,
    pub input: u64,
    pub output: u64,
    pub cost: Cost,
    pub tasks: u64,
    pub ms: u64,
}

/// Everything the view draws for a range and an optional agent filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageSummary {
    pub input: Kpi,
    pub output: Kpi,
    pub tasks: Kpi,
    pub agent_ms: Kpi,
    /// Estimated cost in billionths of a dollar, without the turns of `unpriced`.
    pub cost: Kpi,
    /// Turns of a model without a known price.
    pub unpriced: u64,
    /// Share of the input that came from the cache, 0..=100.
    pub cache_pct: u32,
    /// Output tokens per turn, times 10 (one decimal).
    pub output_per_turn_x10: u64,
    pub turns: u64,
    /// The most distinct agents active in the same hour of the same day.
    pub max_concurrent: u32,
    /// Input, output, cost, tasks and agent time, oldest bar first, newest last. One bar per
    /// day, or per group of days (the newest groups are full) when the range has more than 30
    /// days.
    pub mini: [Vec<u64>; KPIS],
    /// `(input, output)` per day, oldest first; one entry per day of the range.
    pub by_day: Vec<(u64, u64)>,
    /// Days with any activity.
    pub days_active: u32,
    /// Input plus output tokens per active day.
    pub per_day_avg: u64,
    /// Input plus output tokens by `[weekday][hour]`.
    pub heat: [[u64; 24]; 7],
    /// `(weekday, hour)` of the hottest cell (the first one on a tie); `None` if all are 0.
    pub busiest: Option<(u8, u8)>,
    /// Most input first.
    pub models: Vec<UsageLine>,
    /// Per mille of the input plus output tokens by provider, rounded down, so the parts can
    /// sum to slightly under 1000.
    pub providers: [(Provider, u32); 4],
    /// Most input first.
    pub agents: Vec<UsageLine>,
    /// Indexes into `UsageData::limits`: those of the agents the filter lets through, whatever
    /// the range.
    pub limits: Vec<usize>,
}

/// How many headline numbers there are.
pub(super) const KPIS: usize = 5;

/// Most mini-bars a KPI card shows.
const MAX_MINI_BARS: usize = 30;

fn div_round(n: u128, d: u128) -> u128 {
    (n + d / 2).checked_div(d).unwrap_or(0)
}

/// Variation of `cur` against `prev` in percent, rounded, clamped to the `i32` range.
fn delta_pct(cur: u64, prev: u64) -> Option<i32> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use dolf_render::LogoId;

    fn data() -> UsageData {
        UsageData {
            agents: vec![
                ("a0".to_owned(), LogoId::Claude),
                ("a1".to_owned(), LogoId::OpenAi),
            ],
            models: vec![
                ("model-a".to_owned(), Provider::Anthropic),
                ("model-b".to_owned(), Provider::OpenAi),
            ],
            records: Vec::new(),
            limits: Vec::new(),
        }
    }

    fn rec(days_ago: u16, agent: usize, model: usize, input: u64) -> UsageRecord {
        UsageRecord {
            days_ago,
            weekday: 2,
            hour: 10,
            agent,
            model,
            input,
            cached_input: 0,
            output: input / 2,
            turns: 1,
            tasks: 1,
            ms: 60_000,
            cost_nano: input.saturating_mul(3),
            unpriced: 0,
        }
    }

    #[test]
    fn summary_of_empty_data_is_all_zero_and_no_deltas() {
        for range in [Range::Days7, Range::Days30, Range::Days90, Range::All] {
            let s = summarize(&UsageData::default(), range, None);
            for k in [&s.input, &s.output, &s.cost, &s.tasks, &s.agent_ms] {
                assert_eq!(k.value, 0);
                assert_eq!(k.delta_pct, None);
            }
            assert!(s.models.is_empty() && s.agents.is_empty());
            assert_eq!(s.busiest, None);
            assert_eq!(s.days_active, 0);
            assert_eq!(s.per_day_avg, 0);
            assert_eq!(s.cache_pct, 0);
            assert_eq!(s.output_per_turn_x10, 0);
            assert_eq!(s.max_concurrent, 0);
            assert!(s.heat.iter().flatten().all(|&v| v == 0));
        }
    }

    #[test]
    fn range_filters_records() {
        let mut d = data();
        d.records = vec![rec(3, 0, 0, 10), rec(10, 0, 0, 10), rec(40, 0, 0, 10)];
        let n = |r| summarize(&d, r, None).tasks.value;
        assert_eq!(n(Range::Days7), 1);
        assert_eq!(n(Range::Days30), 2);
        assert_eq!(n(Range::Days90), 3);
        assert_eq!(n(Range::All), 3);
        assert_eq!(Range::Days7.days(), Some(7));
        assert_eq!(Range::All.days(), None);
    }

    #[test]
    fn delta_compares_with_the_previous_period() {
        let mut d = data();
        d.records = vec![rec(2, 0, 0, 100), rec(9, 0, 0, 50)];
        let s = summarize(&d, Range::Days7, None);
        assert_eq!(s.input.value, 100);
        assert_eq!(s.input.delta_pct, Some(100));
        assert_eq!(summarize(&d, Range::All, None).input.delta_pct, None);
        // Nothing in the previous period: no delta.
        d.records = vec![rec(2, 0, 0, 100)];
        assert_eq!(summarize(&d, Range::Days7, None).input.delta_pct, None);
        // A drop.
        d.records = vec![rec(2, 0, 0, 50), rec(9, 0, 0, 100)];
        assert_eq!(summarize(&d, Range::Days7, None).input.delta_pct, Some(-50));
    }

    #[test]
    fn agent_filter_restricts_every_block() {
        let mut d = data();
        let mut r0 = rec(1, 0, 0, 100);
        r0.hour = 8;
        let mut r1 = rec(1, 1, 1, 30);
        r1.hour = 15;
        d.records = vec![r0, r1];
        let s = summarize(&d, Range::Days7, Some(1));
        assert_eq!(s.input.value, 30);
        assert_eq!(s.tasks.value, 1);
        assert_eq!(s.by_day.iter().map(|b| b.0).sum::<u64>(), 30);
        assert_eq!(s.heat[2][8], 0);
        assert_eq!(s.heat[2][15], 45);
        assert_eq!(s.busiest, Some((2, 15)));
        assert_eq!(s.models.len(), 1);
        assert_eq!(s.models[0].id, 1);
        assert_eq!(s.agents.len(), 1);
        assert_eq!(s.max_concurrent, 1);
        let all = summarize(&d, Range::Days7, None);
        assert_eq!(all.models.len(), 2);
        assert_eq!(all.models[0].id, 0, "sorted by input, descending");
        assert_eq!(all.agents[0].id, 0);
    }

    #[test]
    fn cache_share_and_per_turn() {
        let mut d = data();
        let mut r = rec(0, 0, 0, 1000);
        r.cached_input = 980;
        r.output = 2290;
        r.turns = 100;
        d.records = vec![r];
        let s = summarize(&d, Range::Days7, None);
        assert_eq!(s.cache_pct, 98);
        assert_eq!(s.output_per_turn_x10, 229);
        assert_eq!(s.turns, 100);
    }

    #[test]
    fn up_to_n_at_once_counts_distinct_agents_in_one_hour_of_one_day() {
        let mut d = data();
        d.records = vec![
            rec(1, 0, 0, 1),
            rec(1, 1, 0, 1),
            rec(1, 1, 1, 1),
            rec(2, 0, 0, 1),
        ];
        assert_eq!(summarize(&d, Range::Days7, None).max_concurrent, 2);
        let mut other_hour = rec(1, 1, 0, 1);
        other_hour.hour = 11;
        d.records = vec![rec(1, 0, 0, 1), other_hour];
        assert_eq!(summarize(&d, Range::Days7, None).max_concurrent, 1);
    }

    #[test]
    fn mini_bars_cover_the_range_and_group_above_30() {
        let mut d = data();
        d.records = vec![rec(0, 0, 0, 7), rec(6, 0, 0, 3)];
        let s = summarize(&d, Range::Days7, None);
        assert_eq!(s.by_day.len(), 7);
        assert_eq!(s.mini[0].len(), 7);
        assert_eq!(s.mini[0][6], 7, "newest day is the last bar");
        assert_eq!(s.mini[0][0], 3);
        assert_eq!(s.days_active, 2);
        // Tokens (input + output) over the two active days: (7 + 3 + 3 + 1) / 2.
        assert_eq!(s.per_day_avg, 7);
        d.records = (0..90).map(|i| rec(i, 0, 0, 1)).collect();
        let s = summarize(&d, Range::Days90, None);
        assert_eq!(s.by_day.len(), 90);
        assert_eq!(s.mini[0].len(), 30);
        assert!(s.mini[0].iter().all(|&v| v == 3));
        assert_eq!(s.mini[2].iter().sum::<u64>(), 270);
        assert_eq!(s.mini[3].iter().sum::<u64>(), 90);
        d.records = vec![rec(100, 0, 0, 5)];
        let s = summarize(&d, Range::All, None);
        assert_eq!(s.by_day.len(), 101);
        assert!(s.mini[0].len() <= 30);
        assert_eq!(s.mini[0].iter().sum::<u64>(), 5);
    }

    #[test]
    fn providers_are_per_mille_of_tokens() {
        let mut d = data();
        let mut a = rec(0, 0, 0, 300);
        a.output = 0;
        let mut b = rec(0, 0, 1, 100);
        b.output = 0;
        d.records = vec![a, b];
        let s = summarize(&d, Range::Days7, None);
        let get = |p| s.providers.iter().find(|x| x.0 == p).map(|x| x.1);
        assert_eq!(get(Provider::Anthropic), Some(750));
        assert_eq!(get(Provider::OpenAi), Some(250));
        assert_eq!(get(Provider::Google), Some(0));
    }

    #[test]
    fn cost_is_added_up_and_missing_prices_are_told() {
        let mut d = data();
        let mut unknown = rec(1, 1, 1, 50);
        unknown.cost_nano = 0;
        unknown.unpriced = 4;
        d.records = vec![rec(0, 0, 0, 100), rec(8, 0, 0, 50), unknown];
        let s = summarize(&d, Range::Days7, None);
        assert_eq!((s.cost.value, s.cost.delta_pct), (300, Some(100)));
        assert_eq!(s.unpriced, 4);
        let cost = |nano, unpriced| Cost { nano, unpriced };
        let costs: Vec<Cost> = s.models.iter().map(|m| m.cost).collect();
        assert_eq!(costs, [cost(300, 0), cost(0, 4)]);
        assert_eq!(s.agents[1].cost, cost(0, 4));
        assert_eq!(s.mini[2].iter().sum::<u64>(), 300);
    }

    #[test]
    fn limits_follow_the_agent_filter_and_not_the_range() {
        let mut d = data();
        let limit = |agent| UsageLimit {
            agent,
            window: "weekly".to_owned(),
            used_permille: 20,
            resets: "Sun 14:05".to_owned(),
        };
        d.limits = vec![limit(1), limit(0), limit(9)];
        let of = |range, agent| summarize(&d, range, agent).limits;
        assert_eq!(of(Range::Days7, None), [0, 1]);
        assert_eq!(of(Range::All, None), [0, 1]);
        assert_eq!(of(Range::Days7, Some(0)), [1]);
        assert_eq!(of(Range::Days7, Some(9)).len(), 0);
    }

    #[test]
    fn out_of_range_indices_are_ignored() {
        let mut d = data();
        let mut bad_day = rec(0, 0, 0, 10);
        bad_day.weekday = 7;
        let mut bad_hour = rec(0, 0, 0, 10);
        bad_hour.hour = 24;
        d.records = vec![
            bad_day,
            bad_hour,
            rec(0, 9, 0, 10),
            rec(0, 0, 9, 10),
            rec(0, usize::MAX, usize::MAX, 10),
            rec(0, 0, 0, 5),
        ];
        let s = summarize(&d, Range::Days7, None);
        assert_eq!(s.input.value, 5);
        assert_eq!(s.tasks.value, 1);
        assert_eq!(summarize(&d, Range::Days7, Some(9)).input.value, 0);
    }

    #[test]
    fn extreme_values_saturate_without_panicking() {
        let mut d = data();
        let mut r = rec(0, 0, 0, u64::MAX);
        r.cached_input = u64::MAX;
        r.output = u64::MAX;
        r.turns = u32::MAX;
        r.tasks = u32::MAX;
        r.ms = u64::MAX;
        r.cost_nano = u64::MAX;
        r.unpriced = u32::MAX;
        let mut p = r.clone();
        p.days_ago = 8;
        p.input = 1;
        d.records = vec![r.clone(), r.clone(), p, rec(u16::MAX, 0, 0, u64::MAX)];
        for range in [Range::Days7, Range::Days30, Range::Days90, Range::All] {
            for agent in [None, Some(0), Some(usize::MAX)] {
                let s = summarize(&d, range, agent);
                assert!(s.cache_pct <= 100);
                for t in s.providers.iter().map(|p| p.1) {
                    assert!(t <= 1000);
                }
            }
        }
        let s = summarize(&d, Range::Days7, None);
        assert_eq!(s.input.value, u64::MAX);
        assert_eq!(s.input.delta_pct, Some(i32::MAX));
    }
}
