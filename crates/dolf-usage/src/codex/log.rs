//! The lines of a Codex log, reduced to the fields that are read.

use std::fmt;

use serde::Deserialize;
use serde::de::{Deserializer, IgnoredAny, MapAccess, Visitor};

use crate::lenient::{Num, Text};
use crate::prices::Tokens;

#[derive(Deserialize)]
pub(super) struct Line<'a> {
    #[serde(borrow, default)]
    pub(super) timestamp: Text<'a>,
    #[serde(borrow, default, rename = "type")]
    pub(super) kind: Text<'a>,
    #[serde(borrow, default)]
    pub(super) payload: Payload<'a>,
}

/// The fields used of every kind of payload.
#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Payload<'a> {
    #[serde(borrow, rename = "type")]
    pub(super) kind: Text<'a>,
    #[serde(borrow)]
    pub(super) id: Text<'a>,
    #[serde(borrow)]
    pub(super) forked_from_id: Text<'a>,
    #[serde(borrow)]
    pub(super) thread_source: Text<'a>,
    pub(super) source: IsObject,
    #[serde(borrow)]
    pub(super) model: Text<'a>,
    #[serde(borrow)]
    pub(super) turn_id: Text<'a>,
    #[serde(borrow)]
    pub(super) response_id: Text<'a>,
    pub(super) usage: Option<Usage>,
    pub(super) info: Option<Info>,
    #[serde(borrow)]
    pub(super) rate_limits: Option<RateLimits<'a>>,
    pub(super) duration_ms: Num,
}

/// Whether the value is an object: `source` is a word for the user's threads and
/// `{"subagent": …}` for the others.
#[derive(Default)]
pub(super) struct IsObject(pub(super) bool);

impl<'de> Deserialize<'de> for IsObject {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = IsObject;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a word or an object")
            }
            fn visit_str<E>(self, _: &str) -> Result<IsObject, E> {
                Ok(IsObject(false))
            }
            fn visit_unit<E>(self) -> Result<IsObject, E> {
                Ok(IsObject(false))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<IsObject, A::Error> {
                while a.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
                Ok(IsObject(true))
            }
        }
        d.deserialize_any(V)
    }
}

// The names are Codex's.
#[allow(clippy::struct_field_names)]
#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Usage {
    pub(super) input_tokens: Num,
    pub(super) cached_input_tokens: Num,
    pub(super) cache_write_input_tokens: Num,
    pub(super) output_tokens: Num,
    pub(super) total_tokens: Num,
}

impl Usage {
    pub(super) fn tokens(&self) -> Tokens {
        let input = self.input_tokens.count();
        let cache_read = self.cached_input_tokens.count().min(input);
        let cache_write = self
            .cache_write_input_tokens
            .count()
            .min(input - cache_read);
        Tokens {
            fresh: input - cache_read - cache_write,
            cache_read,
            cache_write,
            cache_write_long: 0,
            output: self.output_tokens.count(),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Info {
    pub(super) total_token_usage: Option<Usage>,
    pub(super) last_token_usage: Option<Usage>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct RateLimits<'a> {
    #[serde(borrow)]
    pub(super) limit_id: Text<'a>,
    pub(super) primary: Option<Window>,
    pub(super) secondary: Option<Window>,
}

#[allow(clippy::struct_field_names)]
#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Window {
    pub(super) used_percent: Num,
    pub(super) window_minutes: Num,
    pub(super) resets_at: Num,
}
