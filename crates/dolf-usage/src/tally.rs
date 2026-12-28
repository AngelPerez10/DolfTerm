//! Adds the responses of one log up by local hour and model.

use std::collections::BTreeMap;

use crate::clock::{LocalClock, Slot};
use crate::prices::{Extras, Tokens, cost_nano};

/// Most characters of a model name.
const MAX_MODEL_CHARS: usize = 64;
/// Most distinct models counted apart in one log; the rest share [`OTHER_MODEL`].
pub(crate) const MAX_MODELS: usize = 64;
const OTHER_MODEL: &str = "other";

/// The name a model is counted and shown under: lower case, without the vendor or region prefix,
/// the date, the context-size suffix and the version Bedrock adds (`us.anthropic.claude-opus-4-1-20250805-v1:0` and
/// `claude-opus-4-1[1m]` are `claude-opus-4-1`).
///
/// The name comes from a file `DolfTerm` does not control and is drawn: a name with anything but
/// ASCII letters, digits and `.-_:/@[]`, or a longer one than 64 characters, is `other`.
#[must_use]
pub fn model_name(raw: &str) -> String {
    let raw = raw.trim();
    let allowed = |c: char| c.is_ascii_alphanumeric() || ".-_:/@[]".contains(c);
    if raw.is_empty() || raw.len() > MAX_MODEL_CHARS || !raw.chars().all(allowed) {
        return OTHER_MODEL.to_owned();
    }
    let lower = raw.to_ascii_lowercase();
    let mut m = lower.rsplit('/').next().unwrap_or(&lower);
    m = m.split(['[', '@']).next().unwrap_or(m);
    if let Some((_, rest)) = m.split_once("anthropic.") {
        m = rest;
    }
    // In the names of others both are part of the model: `deepseek-v3`, `qwen3:8b`.
    if m.starts_with("claude") {
        m = m.split(':').next().unwrap_or(m);
        if let Some((rest, version)) = m.rsplit_once("-v")
            && !version.is_empty()
            && version.bytes().all(|b| b.is_ascii_digit())
        {
            m = rest;
        }
    }
    m = m.strip_suffix("-latest").unwrap_or(m);
    m = without_date(m);
    if m.is_empty() {
        OTHER_MODEL.to_owned()
    } else {
        m.to_owned()
    }
}

/// `m` without a final `-20YYMMDD` or `-20YY-MM-DD`.
fn without_date(m: &str) -> &str {
    let shape = |s: &str, dashes: &[usize]| {
        s.starts_with("-20")
            && s.bytes().enumerate().all(|(i, b)| {
                if dashes.contains(&i) {
                    b == b'-'
                } else {
                    b.is_ascii_digit()
                }
            })
    };
    for (len, dashes) in [(9, &[0][..]), (11, &[0, 5, 8][..])] {
        if let Some(at) = m.len().checked_sub(len)
            && shape(&m[at..], dashes)
        {
            return &m[..at];
        }
    }
    m
}

/// What one model did in one local hour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    /// All the input, cached or not.
    pub(crate) input: u64,
    /// The part of `input` read from the cache.
    pub(crate) cached: u64,
    pub(crate) output: u64,
    pub(crate) turns: u32,
    pub(crate) tasks: u32,
    pub(crate) ms: u64,
    /// Billionths of a dollar at list prices, of the priced responses.
    pub(crate) cost_nano: u64,
    /// Responses of a model without a known price.
    pub(crate) unpriced: u32,
}

impl Counts {
    pub(crate) fn add(&mut self, o: &Counts) {
        self.input = self.input.saturating_add(o.input);
        self.cached = self.cached.saturating_add(o.cached);
        self.output = self.output.saturating_add(o.output);
        self.turns = self.turns.saturating_add(o.turns);
        self.tasks = self.tasks.saturating_add(o.tasks);
        self.ms = self.ms.saturating_add(o.ms);
        self.cost_nano = self.cost_nano.saturating_add(o.cost_nano);
        self.unpriced = self.unpriced.saturating_add(o.unpriced);
    }
}

/// The sums of one log: models, and counts by local hour and index into them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sums {
    pub(crate) models: Vec<String>,
    pub(crate) hours: BTreeMap<(Slot, usize), Counts>,
}

impl Sums {
    pub(crate) fn model(&mut self, name: &str) -> usize {
        if let Some(i) = self.models.iter().position(|m| m == name) {
            return i;
        }
        if self.models.len() >= MAX_MODELS && name != OTHER_MODEL {
            return self.model(OTHER_MODEL);
        }
        self.models.push(name.to_owned());
        self.models.len() - 1
    }
}

/// Adds up one log as its reader goes through it.
#[derive(Debug)]
pub(crate) struct Tally<'c> {
    clock: &'c mut LocalClock,
    sums: Sums,
}

impl<'c> Tally<'c> {
    pub(crate) fn new(clock: &'c mut LocalClock) -> Self {
        Self {
            clock,
            sums: Sums::default(),
        }
    }

    fn at(&mut self, at_ms: i64, model: usize) -> Option<&mut Counts> {
        let slot = self.clock.slot(at_ms)?;
        Some(self.sums.hours.entry((slot, model)).or_default())
    }

    /// The index of a model, by its raw name.
    pub(crate) fn model(&mut self, raw: &str) -> usize {
        self.sums.model(&model_name(raw))
    }

    /// One response. One with no tokens at all is not counted.
    pub(crate) fn response(&mut self, at_ms: i64, model: usize, t: Tokens, x: Extras) {
        if t == Tokens::default() {
            return;
        }
        let cost = self
            .sums
            .models
            .get(model)
            .and_then(|m| cost_nano(m, &t, x));
        if let Some(c) = self.at(at_ms, model) {
            c.add(&Counts {
                input: t.input(),
                cached: t.cache_read,
                output: t.output,
                turns: 1,
                cost_nano: cost.unwrap_or(0),
                unpriced: u32::from(cost.is_none()),
                ..Counts::default()
            });
        }
    }

    /// One thing the user asked for.
    pub(crate) fn task(&mut self, at_ms: i64, model: usize) {
        if let Some(c) = self.at(at_ms, model) {
            c.tasks = c.tasks.saturating_add(1);
        }
    }

    /// Time the agent worked.
    pub(crate) fn time(&mut self, at_ms: i64, model: usize, ms: u64) {
        if ms > 0
            && let Some(c) = self.at(at_ms, model)
        {
            c.ms = c.ms.saturating_add(ms);
        }
    }

    pub(crate) fn finish(self) -> Sums {
        self.sums
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_names_are_normalised() {
        for (raw, name) in [
            ("claude-opus-5-6", "claude-opus-5-6"),
            ("claude-opus-5-6[1m]", "claude-opus-5-6"),
            ("claude-opus-4-20250514", "claude-opus-4"),
            (
                "us.anthropic.claude-opus-4-1-20250805-v1:0",
                "claude-opus-4-1",
            ),
            ("anthropic/claude-sonnet-4-5@20250929", "claude-sonnet-4-5"),
            ("GPT-6.3-Astra", "gpt-6.3-astra"),
            ("openai/gpt-5-2025-08-07", "gpt-5"),
            ("gpt-5.1-codex-max", "gpt-5.1-codex-max"),
            ("gemini-pro-latest", "gemini-pro"),
            ("model-vision", "model-vision"),
            ("claude-3-5-sonnet-v2@20241022", "claude-3-5-sonnet"),
            // Only Bedrock's names end in a version that is not part of the model's.
            ("deepseek-v3", "deepseek-v3"),
            ("deepseek-ai/DeepSeek-V4", "deepseek-v4"),
            ("qwen3:8b", "qwen3:8b"),
            ("qwen3:70b", "qwen3:70b"),
        ] {
            assert_eq!(model_name(raw), name, "{raw}");
            // The cache checks again the names it wrote.
            assert_eq!(model_name(name), name);
        }
    }

    #[test]
    fn hostile_model_names_become_other() {
        let long = "a".repeat(65);
        for raw in [
            "",
            "  ",
            "a b",
            "a\u{202e}b",
            "a\nb",
            "modélo",
            "<synthetic>",
            "[1m]",
            &long,
        ] {
            assert_eq!(model_name(raw), "other", "{raw:?}");
        }
    }

    #[test]
    fn too_many_models_share_one_entry() {
        let mut s = Sums::default();
        for i in 0..200 {
            s.model(&format!("m{i}"));
        }
        assert!(s.models.len() <= MAX_MODELS + 1);
        assert_eq!(s.model("m0"), 0);
        assert_eq!(s.model("m150"), s.model(OTHER_MODEL));
    }
}
