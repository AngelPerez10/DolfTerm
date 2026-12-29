//! Usage records and the summaries derived from them.

mod summary;

use dolf_render::LogoId;

pub use summary::summarize;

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
    /// When it starts again: "Sun 14:05". Empty while it has not started.
    pub resets: String,
}

impl UsageLimit {
    /// When it starts again, in words.
    pub(crate) fn when(&self) -> String {
        if self.resets.is_empty() {
            "Not started".to_owned()
        } else {
            format!("Resets {}", self.resets)
        }
    }

    /// Whether little is left: 90 % or more is spent. Every bar and ring warns from there.
    #[must_use]
    pub fn is_high(&self) -> bool {
        self.used_permille >= 900
    }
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

#[cfg(test)]
mod tests;
