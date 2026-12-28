//! What the coding agents really consumed, read from the logs they leave on this computer.
//!
//! [`scan`] adds up the tokens, the turns, the tasks and the working time of Claude Code and
//! Codex by local hour and model, and estimates their cost at API list prices. It only reads:
//! no network, no credentials, and nothing of what the user or the agent wrote is ever kept,
//! returned or logged (security rule S26).
#![forbid(unsafe_code)]

mod cache;
mod claude;
mod clock;
mod codex;
mod lenient;
mod lines;
mod prices;
mod scan;
mod tally;
mod walk;

pub use clock::{LocalClock, LocalTime, month_and_day, weekday_of};
pub use scan::{Row, Stats, Usage, scan};
pub use tally::model_name;
pub use walk::Roots;

/// The agents whose logs are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Agent {
    /// Claude Code.
    Claude,
    /// Codex CLI.
    Codex,
}

/// How much of the user's plan is spent, as the agent last wrote it down.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanLimit {
    /// Who said it.
    pub agent: Agent,
    /// Which limit (`codex`, or a model with its own), normalised as a model name.
    pub id: String,
    /// The length of the window, in minutes: 300 or 10 080.
    pub window_minutes: u32,
    /// Spent, in thousandths. It can go over 1000.
    pub used_permille: u32,
    /// When the window starts again, in Unix seconds.
    pub resets_at: i64,
    /// When the agent wrote it, in Unix milliseconds.
    pub seen_ms: i64,
}

/// FNV-1a: a hash that is the same in every version, for what is saved on disk.
fn stable_hash(parts: &[&str]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mut eat = |b: u8| h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    for part in parts {
        part.bytes().for_each(&mut eat);
        // Not a byte of UTF-8: ("ab", "c") and ("a", "bc") differ.
        eat(0xff);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::stable_hash;

    #[test]
    fn the_hash_is_stable_and_separates_its_parts() {
        // FNV-1a of 0xff alone, and of "a" and 0xff.
        assert_eq!(stable_hash(&[""]), 0xaf64_724c_8602_eb6e);
        assert_ne!(stable_hash(&["ab", "c"]), stable_hash(&["a", "bc"]));
        assert_ne!(stable_hash(&["a"]), stable_hash(&["a", ""]));
    }
}
