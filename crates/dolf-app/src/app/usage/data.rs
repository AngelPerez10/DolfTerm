//! From what the logs say to what the view draws.

use std::collections::HashMap;

use dolf_render::LogoId;
use dolf_ui::chrome::sidebar::quota::{Meters, Pace};
use dolf_ui::views::usage::{Provider, UsageData, UsageLimit, UsageRecord, UsageSource, WEEKDAYS};
use dolf_usage::pace::Pace as Readings;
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
    Some(UsageLimit {
        agent: agent_index(limit.agent),
        window: match &limit.model {
            // The window first: a long name is what a narrow view cuts.
            Some(model) => format!("{window} \u{b7} {model}"),
            None => window,
        },
        used_permille: limit.used_permille,
        resets: if limit.started {
            when(resets_ms, clock)
        } else {
            String::new()
        },
    })
}

/// "14:05" today, "Sun 4 Jan 14:05" another day.
fn when(at_ms: i64, clock: &mut LocalClock) -> String {
    let (today, at) = (clock.local(clock.now_ms()), clock.local(at_ms));
    if at.day == today.day {
        time(at)
    } else {
        format!("{} {}", date(at.day), time(at))
    }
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

/// The readings of a weekly plan, with the local days they fall in.
pub(super) fn view_pace(readings: Readings, clock: &mut LocalClock) -> Pace {
    const DAY: i64 = 24 * 3600;
    // A day later, back to its midnight.
    let next = clock.local((readings.starts_at + DAY) * 1000);
    let since_midnight = i64::from(next.hour) * 3600 + i64::from(next.minute) * 60;
    Pace {
        starts_at: readings.starts_at,
        resets_at: readings.resets_at,
        midnight: readings.starts_at + DAY - since_midnight,
        weekday: weekday_of(next.day),
        points: readings.points,
    }
}

pub(super) fn meters(
    usage: &Usage,
    data: &UsageData,
    stamp: &str,
    paces: Vec<Readings>,
    clock: &mut LocalClock,
) -> Meters {
    let reset = |logo, minutes| {
        let mut limits = usage.limits.iter();
        let limit = limits.find(|limit| {
            limit.model.is_none() && face(limit.agent).1 == logo && limit.window_minutes == minutes
        });
        limit.map(|limit| limit.resets_at)
    };
    let source = UsageSource::Read(format!("Updated {stamp}"));
    let mut meters = Meters::new(data, source, reset);
    for agent in Agent::ALL {
        let of_plan = usage
            .limits
            .iter()
            .filter(|l| l.agent == agent && l.model.is_none());
        if let Some(seen_ms) = of_plan.map(|l| l.seen_ms).max() {
            meters = meters.with_seen(face(agent).1, format!("Updated {}", when(seen_ms, clock)));
        }
    }
    paces.into_iter().fold(meters, |meters, readings| {
        let logo = face(readings.agent).1;
        meters.with_pace(logo, view_pace(readings, clock))
    })
}

/// How the week of the sample data goes at `now_ms`.
#[cfg(debug_assertions)]
pub(super) fn sample_paces(now_ms: i64) -> [(LogoId, Pace); 2] {
    const HOUR: i64 = 3600;
    let mut clock = LocalClock::system(now_ms);
    let now = now_ms / 1000;
    let mut pace = |agent, hours: i64, points: &[(i64, u32)]| {
        let starts_at = now - hours * HOUR;
        let readings = Readings {
            agent,
            starts_at,
            resets_at: starts_at + 7 * 24 * HOUR,
            points: points
                .iter()
                .map(|&(at, used)| (starts_at + at * HOUR, used))
                .collect(),
        };
        (face(agent).1, view_pace(readings, &mut clock))
    };
    [
        pace(
            Agent::Claude,
            100,
            &[
                (8, 30),
                (28, 45),
                (34, 140),
                (56, 160),
                (78, 265),
                (100, 315),
            ],
        ),
        pace(
            Agent::Codex,
            122,
            &[
                (6, 90),
                (30, 210),
                (54, 420),
                (80, 640),
                (102, 700),
                (122, 920),
            ],
        ),
    ]
}
