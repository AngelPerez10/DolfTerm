//! What the view says, for its drawing and for its accessibility tree.

use super::format::{WEEKDAYS, format_cost, format_count, format_tokens};
use super::layout::{UsageSource, UsageViewState};
use super::model::{Provider, Range, UsageData, UsageLimit, UsageLine, UsageSummary};

/// What stands for a figure while there is no data.
pub(super) const DASH: &str = "\u{2014}";

pub(super) const TITLE: &str = "Agent usage";
pub(super) const LIMITS: (&str, &str) = ("PLAN LIMITS", "as the agent last said");
pub(super) const TOKENS: &str = "TOKENS BY DAY";
pub(super) const HEAT: &str = "WHEN THEY WORK";
pub(super) const MODELS: &str = "MODELS";
pub(super) const AGENTS: &str = "AGENTS";
/// Under the rows of [`AGENTS`].
pub(super) const AGENTS_NOTE: &str = "click one to see only its usage";

pub(super) fn segment(r: Range) -> &'static str {
    match r {
        Range::Days7 => "7 days",
        Range::Days30 => "30 days",
        Range::Days90 => "90 days",
        Range::All => "All",
    }
}

/// The period and how old the data is.
pub(super) fn subtitle(st: &UsageViewState) -> String {
    let range = match st.range {
        Range::Days7 => "Last 7 days",
        Range::Days30 => "Last 30 days",
        Range::Days90 => "Last 90 days",
        Range::All => "All time",
    };
    match &st.source {
        UsageSource::Reading => format!("{range} \u{b7} reading\u{2026}"),
        UsageSource::Read(at) => format!("{range} \u{b7} updated {at}"),
        UsageSource::Off | UsageSource::Failed => range.to_owned(),
    }
}

/// Why there is no data, and what to do about it.
pub(super) fn empty_note(source: &UsageSource) -> (&'static str, &'static str) {
    match source {
        UsageSource::Reading => (
            "Reading the agents\u{2019} logs\u{2026}",
            "Claude Code and Codex CLI, on this computer only",
        ),
        UsageSource::Read(_) => (
            "No agent data yet",
            "Usage appears here once Claude Code or Codex CLI has worked",
        ),
        UsageSource::Off => (
            "Agent usage is off",
            "Set agent_usage = true in config.toml to turn it on",
        ),
        UsageSource::Failed => (
            "The agents\u{2019} logs could not be read",
            "Press F5 to try again",
        ),
    }
}

/// `summary`, or a dash while there is no data.
fn unless(empty: bool, summary: impl FnOnce() -> String) -> String {
    if empty { DASH.to_owned() } else { summary() }
}

pub(super) fn tokens_summary(sum: &UsageSummary, empty: bool) -> String {
    unless(empty, || {
        format!(
            "{} of {} days with agents \u{b7} {}/day",
            sum.days_active,
            sum.by_day.len(),
            format_tokens(sum.per_day_avg)
        )
    })
}

/// The most input and output of a day, which give the scale of the chart.
pub(super) fn peaks(sum: &UsageSummary, empty: bool) -> [String; 2] {
    let most = |of: fn(&(u64, u64)) -> u64| sum.by_day.iter().map(of).max().unwrap_or(0);
    [most(|d| d.0), most(|d| d.1)].map(|v| unless(empty, || format_tokens(v)))
}

pub(super) fn heat_summary(sum: &UsageSummary, empty: bool) -> String {
    match sum.busiest {
        Some((w, h)) if !empty => format!(
            "most active {} {h} h",
            WEEKDAYS.get(usize::from(w)).copied().unwrap_or(DASH)
        ),
        _ => format!("most active {DASH}"),
    }
}

pub(super) fn models_summary(sum: &UsageSummary, empty: bool) -> String {
    unless(empty, || plural(sum.models.len(), "model", "models"))
}

pub(super) fn agents_summary(sum: &UsageSummary, empty: bool) -> String {
    unless(empty, || plural(sum.agents.len(), "agent", "agents"))
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{} {many}", whole(n))
    }
}

fn whole(n: usize) -> String {
    format_count(u64::try_from(n).unwrap_or(u64::MAX))
}

/// The row after the last model that has one.
pub(super) fn more(n: usize) -> String {
    format!("{} more", whole(n))
}

/// The agent of a limit and its window; `None` for an agent that is not in `data`.
pub(super) fn limit_name(data: &UsageData, limit: &UsageLimit) -> Option<String> {
    let (name, _) = data.agents.get(limit.agent)?;
    Some(format!("{name} \u{b7} {}", limit.window))
}

/// How much of a limit is spent, and when it starts again.
pub(super) fn limit_state(limit: &UsageLimit) -> [String; 2] {
    let percent = limit.used_permille.saturating_add(5) / 10;
    let when = if limit.resets.is_empty() {
        "not started".to_owned()
    } else {
        format!("resets {}", limit.resets)
    };
    [format!("{percent}% used"), when]
}

pub(super) fn provider_name(p: Provider) -> &'static str {
    match p {
        Provider::Anthropic => "Anthropic",
        Provider::OpenAi => "OpenAI",
        Provider::Google => "Google",
        Provider::Other => "Other",
    }
}

/// The share of a company, `share` in thousandths.
pub(super) fn provider_share(p: Provider, share: u32) -> String {
    format!("{} {}%", provider_name(p), (share + 5) / 10)
}

/// A model in full: its name and company, and its figures.
pub(super) fn model_lines(name: &str, provider: Provider, line: &UsageLine) -> [String; 2] {
    [
        format!("{name} \u{b7} {}", provider_name(provider)),
        format!(
            "input {} \u{b7} output {} \u{b7} {} \u{b7} {} tasks",
            format_tokens(line.input),
            format_tokens(line.output),
            format_cost(line.cost),
            format_count(line.tasks)
        ),
    ]
}
