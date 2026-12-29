//! A small immutable summary shared by the footer and the terminal panes. No log
//! reads, clock queries or full-history scans during drawing.

mod card;
mod draw;
mod pace;
mod pane;
#[cfg(test)]
mod tests;
mod tokens;

use dolf_render::{Color, LogoId};

use crate::chrome::theme::{DONE_GREEN, LIMIT_HIGH};
use crate::views::usage::{UsageData, UsageLimit, UsageSource};
pub(super) use draw::center;
pub use draw::{draw_meters, meter_at};
pub use pace::Pace;
pub use pane::{PANE_HEIGHT, PANE_WIDTH, PaneUsage};

/// The colour of what is spent of `limit`.
fn spent_color(limit: &UsageLimit) -> Color {
    if limit.is_high() {
        LIMIT_HIGH
    } else {
        DONE_GREEN
    }
}

/// A plan window, distinct from a model-specific limit.
#[derive(Debug, Clone)]
struct Window {
    limit: UsageLimit,
    resets_at: i64,
}

/// Oldest day on the left, today on the right. Counts include cached input as in
/// the Agent usage tab.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Tokens {
    input: u64,
    output: u64,
}

impl Tokens {
    fn add(&mut self, input: u64, output: u64) {
        self.input = self.input.saturating_add(input);
        self.output = self.output.saturating_add(output);
    }

    fn total(self) -> u64 {
        self.input.saturating_add(self.output)
    }
}

#[derive(Debug, Clone)]
struct Meter {
    name: String,
    logo: LogoId,
    windows: [Option<Window>; 2],
    days: [Tokens; 7],
    total: Tokens,
    today: usize,
    pace: Option<Pace>,
    /// When its limits were read, in words.
    seen: Option<String>,
}

impl Meter {
    fn windows(&self, now: i64) -> impl Iterator<Item = &UsageLimit> {
        self.windows
            .iter()
            .flatten()
            .filter(move |w| w.resets_at > now)
            .map(|w| &w.limit)
    }

    /// Show the most constrained window. In a tie prefer the shorter period.
    fn primary(&self, now: i64) -> Option<&UsageLimit> {
        self.windows(now)
            .max_by_key(|w| (w.used_permille, w.window == "5 hours"))
    }
}

#[derive(Debug, Default, Clone)]
pub struct Meters {
    agents: Vec<Meter>,
    source: UsageSource,
}

impl Meters {
    /// Summarize all agents once per successful scan, independently of the selected
    /// agent, range or sidebar filter. Expiry is in Unix seconds, never derived from
    /// the formatted local time.
    #[must_use]
    pub fn new(
        data: &UsageData,
        source: UsageSource,
        reset: impl Fn(LogoId, u32) -> Option<i64>,
    ) -> Self {
        let mut agents: Vec<_> = data
            .agents
            .iter()
            .map(|(name, logo)| Meter {
                name: name.clone(),
                logo: *logo,
                windows: [None, None],
                days: [Tokens::default(); 7],
                total: Tokens::default(),
                today: 0,
                pace: None,
                seen: None,
            })
            .collect();
        for record in &data.records {
            if record.days_ago >= 7
                || record.weekday > 6
                || record.hour > 23
                || record.model >= data.models.len()
            {
                continue;
            }
            if let Some(agent) = agents.get_mut(record.agent) {
                let ago = usize::from(record.days_ago);
                agent.today = (usize::from(record.weekday) + ago) % 7;
                agent.days[6 - ago].add(record.input, record.output);
                agent.total.add(record.input, record.output);
            }
        }
        for limit in &data.limits {
            let (slot, minutes) = match limit.window.as_str() {
                "5 hours" => (0, 300),
                "weekly" => (1, 10_080),
                // A model-specific cap must not masquerade as the plan's cap.
                _ => continue,
            };
            if let Some(meter) = agents.get_mut(limit.agent)
                && let Some(resets_at) = reset(meter.logo, minutes)
            {
                meter.windows[slot] = Some(Window {
                    limit: limit.clone(),
                    resets_at,
                });
            }
        }
        Self { agents, source }
    }

    /// The same, with how the weekly plan of `logo` goes.
    #[must_use]
    pub fn with_pace(mut self, logo: LogoId, pace: Pace) -> Self {
        if let Some(meter) = self.agents.iter_mut().find(|m| m.logo == logo) {
            meter.pace = Some(pace);
        }
        self
    }

    /// The same, with when the limits of `logo` were read: "Updated 14:05". It may be long before
    /// the logs were.
    #[must_use]
    pub fn with_seen(mut self, logo: LogoId, seen: String) -> Self {
        if let Some(meter) = self.agents.iter_mut().find(|m| m.logo == logo) {
            meter.seen = Some(seen);
        }
        self
    }

    /// When the limits of `logo` were read, in words.
    #[must_use]
    pub fn seen(&self, logo: LogoId) -> Option<&str> {
        self.get(logo)?.seen.as_deref()
    }

    /// Keep both plan meters discoverable with no open agent, even when a
    /// provider was removed from PATH. The actual launch list is independent.
    #[must_use]
    pub fn footer_logos(&self, installed: &[LogoId]) -> Vec<LogoId> {
        let enabled = self.source != UsageSource::Off;
        super::AGENTS
            .iter()
            .map(|&(_, id)| id)
            .filter(|id| {
                installed.contains(id) || (enabled && matches!(id, LogoId::Claude | LogoId::OpenAi))
            })
            .collect()
    }

    fn get(&self, logo: LogoId) -> Option<&Meter> {
        self.agents.iter().find(|meter| meter.logo == logo)
    }

    /// The window currently represented by the logo, if known.
    #[must_use]
    pub fn primary(&self, logo: LogoId, now: i64) -> Option<&UsageLimit> {
        self.get(logo)?.primary(now)
    }
}

fn percentage(permille: u32) -> String {
    let whole = permille / 10;
    match permille % 10 {
        0 => format!("{whole}%"),
        part => format!("{whole}.{part}%"),
    }
}

/// What is left of a window, in thousandths.
fn left(used_permille: u32) -> u32 {
    1000_u32.saturating_sub(used_permille)
}

fn fraction(permille: u32) -> f32 {
    f32::from(u16::try_from(permille.min(1000)).unwrap_or(1000)) / 1000.0
}

fn label(logo: LogoId, meter: Option<&Meter>) -> &str {
    match logo {
        LogoId::Claude => "Claude Code",
        LogoId::OpenAi => "Codex CLI",
        _ => meter.map_or_else(
            || {
                super::AGENTS
                    .iter()
                    .find(|(_, id)| *id == logo)
                    .map_or("Agent", |(n, _)| *n)
            },
            |m| m.name.as_str(),
        ),
    }
}
