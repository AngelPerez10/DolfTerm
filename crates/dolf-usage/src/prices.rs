//! API list prices, to estimate what the tokens would cost.
//!
//! Only exact models: a model that is not here has no cost, never a guessed one. Any change here
//! needs a new [`crate::cache::READING`].
//!
//! Sources, read on 2026-12-28 (standard tier):
//! - Anthropic: <https://platform.claude.com/docs/en/about-claude/pricing>
//! - `OpenAI`: <https://developers.openai.com/api/docs/pricing> and, for the models already shut
//!   down, <https://developers.openai.com/api/docs/models>

/// Tokens of one response, split by price.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tokens {
    /// Input neither read from the cache nor written to it.
    pub(crate) fresh: u64,
    pub(crate) cache_read: u64,
    /// Written to the cache with the short lifetime (5 or 30 minutes).
    pub(crate) cache_write: u64,
    /// Written to the cache with the long lifetime (1 hour).
    pub(crate) cache_write_long: u64,
    pub(crate) output: u64,
}

impl Tokens {
    /// Everything sent to the model.
    pub(crate) fn input(&self) -> u64 {
        self.fresh
            .saturating_add(self.cache_read)
            .saturating_add(self.cache_write)
            .saturating_add(self.cache_write_long)
    }

    /// The larger of each count.
    pub(crate) fn max(self, o: Tokens) -> Tokens {
        Tokens {
            fresh: self.fresh.max(o.fresh),
            cache_read: self.cache_read.max(o.cache_read),
            cache_write: self.cache_write.max(o.cache_write),
            cache_write_long: self.cache_write_long.max(o.cache_write_long),
            output: self.output.max(o.output),
        }
    }
}

/// What else changes the price of a response.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Extras {
    /// Fast mode: twice the price.
    pub(crate) fast: bool,
    /// Inference only in the US: 1.1 times the price.
    pub(crate) us_only: bool,
    /// Server-side web searches, at 10 USD per 1000.
    pub(crate) searches: u64,
}

const SEARCH_NANO: u64 = 10_000_000;

/// Prices in billionths of a dollar per token (USD per million tokens, times 1000): input, cache
/// read, short cache write, long cache write, output.
type Rates = [u64; 5];

struct Price {
    model: &'static str,
    rates: Rates,
    /// The rates of a whole request whose input is over this many tokens.
    long: Option<(u64, Rates)>,
}

const fn flat(model: &'static str, rates: Rates) -> Price {
    Price {
        model,
        rates,
        long: None,
    }
}

/// `OpenAI`'s long-context tier: over 272 000 input tokens, twice the input and 1.5 times the
/// output.
const fn tiered(model: &'static str, r: Rates) -> Price {
    let long = [r[0] * 2, r[1] * 2, r[2] * 2, r[3] * 2, r[4] * 3 / 2];
    Price {
        model,
        rates: r,
        long: Some((272_000, long)),
    }
}

/// An `OpenAI` model without a price for cache writes: they count as plain input.
const fn no_write(input: u64, read: u64, output: u64) -> Rates {
    [input, read, input, input, output]
}

#[rustfmt::skip]
const PRICES: &[Price] = &[
    // Anthropic. Writes: 1.25 times the input for 5 minutes, twice for 1 hour.
    flat("claude-fable-5-2", [8_000, 200, 10_000, 16_000, 40_000]),
    flat("claude-mythos-5-2", [8_000, 200, 10_000, 16_000, 40_000]),
    flat("claude-fable-5-1", [10_000, 250, 12_500, 20_000, 50_000]),
    flat("claude-mythos-5-1", [10_000, 250, 12_500, 20_000, 50_000]),
    flat("claude-fable-5", [10_000, 1_000, 12_500, 20_000, 50_000]),
    flat("claude-mythos-5", [10_000, 1_000, 12_500, 20_000, 50_000]),
    flat("claude-opus-5-6", [4_000, 200, 5_000, 8_000, 20_000]),
    flat("claude-opus-5-5", [4_000, 200, 5_000, 8_000, 20_000]),
    flat("claude-opus-5", [5_000, 500, 6_250, 10_000, 25_000]),
    flat("claude-opus-4-8", [5_000, 500, 6_250, 10_000, 25_000]),
    flat("claude-opus-4-7", [5_000, 500, 6_250, 10_000, 25_000]),
    flat("claude-opus-4-6", [5_000, 500, 6_250, 10_000, 25_000]),
    flat("claude-opus-4-5", [5_000, 500, 6_250, 10_000, 25_000]),
    flat("claude-opus-4-1", [15_000, 1_500, 18_750, 30_000, 75_000]),
    flat("claude-opus-4", [15_000, 1_500, 18_750, 30_000, 75_000]),
    flat("claude-sonnet-5-6", [2_000, 100, 2_500, 4_000, 10_000]),
    flat("claude-sonnet-5-5", [2_000, 100, 2_500, 4_000, 10_000]),
    flat("claude-sonnet-5", [2_000, 200, 2_500, 4_000, 10_000]),
    flat("claude-sonnet-4-6", [3_000, 300, 3_750, 6_000, 15_000]),
    flat("claude-sonnet-4-5", [3_000, 300, 3_750, 6_000, 15_000]),
    flat("claude-sonnet-4", [3_000, 300, 3_750, 6_000, 15_000]),
    Price {
        model: "claude-haiku-5-5",
        rates: [100, 10, 125, 200, 500],
        long: Some((100_000, [500, 50, 625, 1_000, 2_500])),
    },
    flat("claude-haiku-4-5", [1_000, 100, 1_250, 2_000, 5_000]),
    // OpenAI. Codex does not say how long a write lives: the 30-minute price.
    tiered("gpt-6.3-astra", [8_000, 400, 10_000, 20_000, 40_000]),
    tiered("gpt-6.2-astra", [8_000, 400, 10_000, 20_000, 40_000]),
    tiered("gpt-6.2-sol", [2_000, 100, 2_500, 5_000, 10_000]),
    tiered("gpt-6.1-sol", [2_000, 100, 2_500, 5_000, 10_000]),
    tiered("gpt-6.1-terra", [1_000, 50, 1_250, 2_500, 5_000]),
    tiered("gpt-6-astra", [10_000, 1_000, 12_500, 25_000, 50_000]),
    tiered("gpt-6-sol", [2_000, 200, 2_500, 5_000, 10_000]),
    tiered("gpt-6-luna", [100, 10, 125, 250, 500]),
    tiered("gpt-5.6-sol", [5_000, 500, 6_250, 12_500, 30_000]),
    tiered("gpt-5.6-terra", [2_000, 200, 2_500, 5_000, 12_000]),
    tiered("gpt-5.6-luna", [200, 20, 250, 500, 1_200]),
    tiered("gpt-5.5", no_write(5_000, 500, 30_000)),
    tiered("gpt-5.5-pro", no_write(30_000, 30_000, 180_000)),
    tiered("gpt-5.4", no_write(2_500, 250, 15_000)),
    tiered("gpt-5.4-pro", no_write(30_000, 30_000, 180_000)),
    flat("gpt-5.4-mini", no_write(750, 75, 4_500)),
    flat("gpt-5.4-nano", no_write(200, 20, 1_250)),
    flat("gpt-5.3-codex", no_write(1_750, 175, 14_000)),
    flat("gpt-5.2", no_write(1_750, 175, 14_000)),
    flat("gpt-5.2-pro", no_write(21_000, 21_000, 168_000)),
    flat("gpt-5.2-codex", no_write(1_750, 175, 14_000)),
    flat("gpt-5.1", no_write(1_250, 125, 10_000)),
    flat("gpt-5.1-codex", no_write(1_250, 125, 10_000)),
    flat("gpt-5.1-codex-max", no_write(1_250, 125, 10_000)),
    flat("gpt-5.1-codex-mini", no_write(250, 25, 2_000)),
    flat("gpt-5", no_write(1_250, 125, 10_000)),
    flat("gpt-5-codex", no_write(1_250, 125, 10_000)),
    flat("gpt-5-mini", no_write(250, 25, 2_000)),
    flat("gpt-5-nano", no_write(50, 5, 400)),
    flat("gpt-5-pro", no_write(15_000, 15_000, 120_000)),
];

/// The cost of a response in billionths of a dollar; `None` for a model without a known price.
/// `model` is a normalised name (see [`crate::model_name`]).
pub(crate) fn cost_nano(model: &str, t: &Tokens, x: Extras) -> Option<u64> {
    let price = PRICES.iter().find(|p| p.model == model)?;
    let rates = match &price.long {
        Some((over, long)) if t.input() > *over => long,
        _ => &price.rates,
    };
    let counts = [
        t.fresh,
        t.cache_read,
        t.cache_write,
        t.cache_write_long,
        t.output,
    ];
    let mut nano: u128 = counts
        .iter()
        .zip(rates)
        .map(|(&n, &r)| u128::from(n) * u128::from(r))
        .sum();
    if x.fast {
        nano *= 2;
    }
    if x.us_only {
        nano = nano * 11 / 10;
    }
    nano += u128::from(x.searches) * u128::from(SEARCH_NANO);
    Some(u64::try_from(nano).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    const USD: u64 = 1_000_000_000;

    fn plain(model: &str, t: Tokens) -> Option<u64> {
        cost_nano(model, &t, Extras::default())
    }

    #[test]
    fn the_worked_example_of_the_official_page() {
        // Opus 5.6: 10 000 uncached, 40 000 cache reads and 15 000 output are 0.04, 0.008 and
        // 0.30 USD.
        let t = Tokens {
            fresh: 10_000,
            cache_read: 40_000,
            output: 15_000,
            ..Tokens::default()
        };
        assert_eq!(plain("claude-opus-5-6", t), Some(USD * 348 / 1000));
    }

    #[test]
    fn cache_writes_cost_by_their_lifetime() {
        let write = Tokens {
            cache_write: 1_000_000,
            ..Tokens::default()
        };
        let long = Tokens {
            cache_write_long: 1_000_000,
            ..Tokens::default()
        };
        assert_eq!(plain("claude-opus-5-6", write), Some(5 * USD));
        assert_eq!(plain("claude-opus-5-6", long), Some(8 * USD));
    }

    #[test]
    fn a_long_prompt_pays_the_long_rates_for_all_of_it() {
        let at = |fresh, cache_read| Tokens {
            fresh,
            cache_read,
            ..Tokens::default()
        };
        // Haiku 5.5: 100 000 tokens at 0.10, one more and everything is at 0.50 (0.05 cached).
        assert_eq!(
            plain("claude-haiku-5-5", at(100_000, 0)),
            Some(100_000 * 100)
        );
        assert_eq!(
            plain("claude-haiku-5-5", at(1, 100_000)),
            Some(500 + 100_000 * 50)
        );
        // GPT-6.3 Astra: 16 USD over 272 000, and the output at 60.
        let t = Tokens {
            fresh: 272_001,
            output: 1_000,
            ..Tokens::default()
        };
        assert_eq!(
            plain("gpt-6.3-astra", t),
            Some(272_001 * 16_000 + 1_000 * 60_000)
        );
    }

    #[test]
    fn extras_multiply_and_searches_add() {
        let t = Tokens {
            output: 1_000_000,
            ..Tokens::default()
        };
        let with = |x| cost_nano("claude-opus-5-6", &t, x);
        let fast = Extras {
            fast: true,
            ..Extras::default()
        };
        assert_eq!(with(fast), Some(40 * USD));
        assert_eq!(
            with(Extras {
                us_only: true,
                ..fast
            }),
            Some(44 * USD)
        );
        assert_eq!(
            with(Extras {
                searches: 1000,
                ..Extras::default()
            }),
            Some(30 * USD)
        );
    }

    #[test]
    fn unknown_models_have_no_price() {
        for m in ["", "claude", "claude-opus-9", "gpt-7", "gpt-6.3-astra-x"] {
            assert_eq!(plain(m, Tokens::default()), None, "{m}");
        }
    }

    #[test]
    fn huge_counts_saturate() {
        let t = Tokens {
            fresh: u64::MAX,
            output: u64::MAX,
            ..Tokens::default()
        };
        assert_eq!(plain("claude-opus-5-6", t), Some(u64::MAX));
    }

    #[test]
    fn the_table_is_sane() {
        for (i, p) in PRICES.iter().enumerate() {
            assert!(
                PRICES[..i].iter().all(|q| q.model != p.model),
                "{} twice",
                p.model
            );
            assert_eq!(p.model, crate::model_name(p.model), "not a normalised name");
            for r in std::iter::once(&p.rates).chain(p.long.as_ref().map(|l| &l.1)) {
                let [input, read, write, long, output] = *r;
                assert!(
                    read <= input && input <= write && write <= long,
                    "{}",
                    p.model
                );
                assert!(output > input, "{}", p.model);
            }
        }
    }
}
