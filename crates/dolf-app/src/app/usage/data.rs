//! From what the logs say to what the view draws.

use std::collections::HashMap;

use dolf_render::LogoId;
use dolf_ui::views::usage::{Provider, UsageData, UsageLimit, UsageRecord, WEEKDAYS};
use dolf_usage::{Agent, LocalClock, LocalTime, PlanLimit, Usage, date_of, weekday_of};

/// How the view shows an agent.
fn face(agent: Agent) -> (&'static str, LogoId) {
    match agent {
        Agent::Claude => ("Claude Code", LogoId::Claude),
        Agent::Codex => ("Codex CLI", LogoId::OpenAi),
    }
}

/// Where [`UsageData::agents`] has `agent`. It always has them all, as [`Agent::ALL`] does: the
/// filter is an index, so it means the same after every reading.
fn agent_index(agent: Agent) -> usize {
    agent as usize
}

/// What the view shows of `usage`.
pub(super) fn view_data(usage: &Usage, clock: &mut LocalClock) -> UsageData {
    let now_ms = clock.now_ms();
    let today = clock.local(now_ms).day;
    let mut models: Vec<(String, Provider)> = Vec::new();
    let mut indexes: HashMap<&str, usize> = HashMap::new();
    let mut records = Vec::with_capacity(usage.rows.len());
    for row in &usage.rows {
        // A clock that was ahead: those hours are today's.
        let Ok(days_ago) = u16::try_from(today.saturating_sub(row.day).max(0)) else {
            continue;
        };
        let model = *indexes.entry(&row.model).or_insert_with(|| {
            models.push((row.model.clone(), provider(&row.model)));
            models.len() - 1
        });
        records.push(UsageRecord {
            days_ago,
            weekday: weekday_of(row.day),
            hour: row.hour,
            agent: agent_index(row.agent),
            model,
            input: row.input,
            cached_input: row.cached,
            output: row.output,
            turns: row.turns,
            tasks: row.tasks,
            ms: row.ms,
            cost_nano: row.cost_nano,
            unpriced: row.unpriced,
        });
    }
    UsageData {
        agents: Agent::ALL
            .map(|agent| {
                let (name, logo) = face(agent);
                (name.to_owned(), logo)
            })
            .to_vec(),
        models,
        records,
        limits: usage
            .limits
            .iter()
            .filter_map(|l| view_limit(l, clock))
            .collect(),
    }
}

/// The company of a model, by the way it names them.
pub(super) fn provider(model: &str) -> Provider {
    let is = |names: &[&str]| names.iter().any(|n| model.starts_with(n));
    if is(&["claude"]) {
        Provider::Anthropic
    } else if is(&["gpt", "codex", "o1", "o3", "o4"]) {
        Provider::OpenAi
    } else if is(&["gemini"]) {
        Provider::Google
    } else {
        Provider::Other
    }
}

/// `limit` in words; `None` once its window started again, since nobody told what is spent now.
pub(super) fn view_limit(limit: &PlanLimit, clock: &mut LocalClock) -> Option<UsageLimit> {
    let resets_ms = limit.resets_at.checked_mul(1000)?;
    if resets_ms <= clock.now_ms() {
        return None;
    }
    let window = match limit.window_minutes {
        10_080 => "weekly".to_owned(),
        1440 => "daily".to_owned(),
        m if m % 1440 == 0 => format!("{} days", m / 1440),
        60 => "1 hour".to_owned(),
        m if m % 60 == 0 => format!("{} hours", m / 60),
        m => format!("{m} min"),
    };
    let now = clock.now_ms();
    let (today, at) = (clock.local(now), clock.local(resets_ms));
    Some(UsageLimit {
        agent: agent_index(limit.agent),
        window: match &limit.model {
            // The window first: a long name is what a narrow view cuts.
            Some(model) => format!("{window} \u{b7} {model}"),
            None => window,
        },
        used_permille: limit.used_permille,
        resets: if !limit.started {
            String::new()
        } else if at.day == today.day {
            time(at)
        } else {
            format!("{} {}", date(at.day), time(at))
        },
    })
}

pub(super) fn time(t: LocalTime) -> String {
    format!("{:02}:{:02}", t.hour, t.minute)
}

/// "Sun 4 Jan".
fn date(day: i32) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (_, month, of_month) = date_of(day);
    let name = |names: &[&'static str], i: u8| names.get(usize::from(i)).copied().unwrap_or("");
    format!(
        "{} {of_month} {}",
        name(&WEEKDAYS, weekday_of(day)),
        name(&MONTHS, month.saturating_sub(1))
    )
}

pub(super) fn meters(
    usage: &Usage,
    data: &UsageData,
    stamp: &str,
) -> dolf_ui::chrome::sidebar::quota::Meters {
    use dolf_ui::chrome::sidebar::quota::Meters;
    use dolf_ui::views::usage::UsageSource;
    Meters::new(
        data,
        UsageSource::Read(format!("Updated {stamp}")),
        |logo, minutes| {
            usage
                .limits
                .iter()
                .find(|limit| {
                    limit.model.is_none()
                        && face(limit.agent).1 == logo
                        && limit.window_minutes == minutes
                })
                .map(|limit| limit.resets_at)
        },
    )
}
