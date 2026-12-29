//! Deterministic sample data for Agent usage.

use dolf_render::LogoId;

use super::model::{Provider, UsageData, UsageLimit, UsageRecord};
use crate::AGENTS;

/// Days of history in the fixture.
const DAYS: u16 = 120;
/// Weekday (0 = Monday) of "today" in the fixture.
const TODAY_WEEKDAY: u16 = 2;

/// Sample data for visual review and image tests: 120 days, every agent of `AGENTS` and generic
/// model names. Only formulas over the indices: no randomness, no clock.
#[must_use]
pub fn fixture() -> UsageData {
    let agents: Vec<(String, LogoId)> = AGENTS
        .iter()
        .map(|&(name, logo)| (name.to_owned(), logo))
        .collect();
    let models: Vec<(String, Provider)> = [
        ("model-a", Provider::Anthropic),
        ("model-b", Provider::Anthropic),
        ("model-c", Provider::OpenAi),
        ("model-d", Provider::OpenAi),
        ("model-e", Provider::Google),
        ("model-f", Provider::Other),
    ]
    .iter()
    .map(|&(name, p)| (name.to_owned(), p))
    .collect();
    let n_agents = agents.len();
    let n_models = models.len();

    let mut records = Vec::new();
    for d in 0..DAYS {
        // A quiet day now and then, and fewer sessions on the weekend.
        if d % 11 == 5 {
            continue;
        }
        let weekday = (TODAY_WEEKDAY + 7 * 18 - d) % 7;
        let sessions: u8 = if weekday >= 5 { 1 } else { 4 };
        // Keep both metered agents visible across the sample week, including a quiet day.
        let extra = if d < 7 { 2 } else { 0 };
        for s in 0..sessions + extra {
            let agent = if s >= sessions {
                usize::from(s - sessions)
            } else {
                (usize::from(d) + usize::from(s) * 3 + usize::from(d / 7)) % n_agents
            };
            let model = (usize::from(d) + usize::from(s) * 2 + agent) % n_models;
            let hour = u8::try_from(9 + (u32::from(d) * 5 + u32::from(s) * 4) % 12).unwrap_or(9);
            let size = 1
                + (u64::from(d) * 37 + u64::from(s) * 91 + u64::try_from(agent).unwrap_or(0) * 53)
                    % 100;
            let input = size * 40_000;
            let turns = 10 + u32::from(s) * 3 + u32::from(d % 7);
            // The last model has no known price.
            let priced = model + 1 < n_models;
            records.push(UsageRecord {
                days_ago: d,
                weekday: u8::try_from(weekday).unwrap_or(0),
                hour,
                agent,
                model,
                input,
                cached_input: input / 10 * (7 + u64::from(s % 3)),
                output: if s >= sessions {
                    input / (4 + u64::from(d % 5))
                } else {
                    input / 25
                },
                turns,
                tasks: 1 + u32::from(s % 2),
                ms: 600_000 + size * 30_000,
                cost_nano: if priced { input * 800 } else { 0 },
                unpriced: if priced { 0 } else { turns },
            });
        }
    }
    let limit = |agent, window: &str, used_permille, resets: &str| UsageLimit {
        agent,
        window: window.to_owned(),
        used_permille,
        resets: resets.to_owned(),
    };
    UsageData {
        agents,
        models,
        records,
        limits: vec![
            limit(0, "5 hours", 640, "15:40"),
            limit(0, "weekly", 315, "Fri 2 Jan 09:00"),
            limit(1, "5 hours", 380, "18:20"),
            limit(1, "weekly", 920, "Sun 4 Jan 14:05"),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_is_deterministic_and_uses_generic_model_names() {
        let a = fixture();
        assert_eq!(a, fixture());
        assert_eq!(a.agents.len(), crate::AGENTS.len());
        assert_ne!(a.models.len(), 0);
        for (name, _) in &a.models {
            let lower = name.to_lowercase();
            for banned in ["gpt", "claude", "gemini", "opus"] {
                assert!(!lower.contains(banned), "{name}");
            }
        }
        assert_eq!(a.records.iter().map(|r| r.days_ago).max(), Some(119));
        for r in &a.records {
            assert!(r.weekday <= 6 && r.hour <= 23);
            assert!(r.agent < a.agents.len() && r.model < a.models.len());
        }
    }
}
