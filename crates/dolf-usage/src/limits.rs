//! How much of a plan is spent.

use std::collections::BTreeMap;

use crate::Agent;

/// Most limits taken from one log (Codex has two, and two more for a model with its own).
pub(crate) const MAX_LIMITS: usize = 64;

/// How much of the user's plan is spent, as the agent last wrote it down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanLimit {
    /// Who said it.
    pub agent: Agent,
    /// The model with a limit of its own, normalised by [`crate::model_name`]; `None` for the
    /// limit of the whole plan.
    pub model: Option<String>,
    /// The length of the window, in minutes: 300 or 10 080.
    pub window_minutes: u32,
    /// Spent, in thousandths. It can go over 1000, up to 10 000.
    pub used_permille: u32,
    /// When the window starts again, in Unix seconds.
    pub resets_at: i64,
    /// Whether it started. If not, nothing is spent and `resets_at` is the earliest it could be.
    pub started: bool,
    /// When the agent wrote it, in Unix milliseconds.
    pub seen_ms: i64,
}

/// The newest reading of each limit, by what tells one from another, which is also the order
/// they are listed in.
#[derive(Default)]
pub(crate) struct Limits(BTreeMap<(Agent, Option<String>, u32), PlanLimit>);

impl Limits {
    pub(crate) fn add(&mut self, new: PlanLimit) {
        let key = (new.agent, new.model.clone(), new.window_minutes);
        match self.0.get(&key) {
            Some(old) if old.seen_ms > new.seen_ms => {}
            _ => {
                self.0.insert(key, new);
            }
        }
    }

    pub(crate) fn into_vec(self) -> Vec<PlanLimit> {
        self.0.into_values().collect()
    }
}
