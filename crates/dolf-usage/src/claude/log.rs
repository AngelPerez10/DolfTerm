//! The lines of a Claude Code log, reduced to the fields that are read.

use std::fmt;

use serde::Deserialize;
use serde::de::{Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};

use crate::lenient::{Flag, Num, Text};
use crate::prices::{Extras, Tokens};

#[derive(Deserialize)]
pub(super) struct Line<'a> {
    #[serde(borrow, default)]
    pub(super) timestamp: Text<'a>,
    #[serde(borrow, default, rename = "requestId")]
    pub(super) request: Text<'a>,
    #[serde(default, rename = "isSidechain")]
    pub(super) sidechain: Flag,
    #[serde(default, rename = "isMeta")]
    pub(super) meta: Flag,
    #[serde(default, rename = "isCompactSummary")]
    pub(super) summary: Flag,
    #[serde(borrow)]
    pub(super) message: Message<'a>,
}

#[derive(Deserialize)]
pub(super) struct Message<'a> {
    #[serde(borrow, default)]
    pub(super) id: Text<'a>,
    #[serde(borrow, default)]
    pub(super) model: Text<'a>,
    #[serde(borrow, default)]
    pub(super) role: Text<'a>,
    #[serde(default)]
    pub(super) usage: Option<Usage>,
    #[serde(default)]
    pub(super) content: Content,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct Usage {
    pub(super) input_tokens: Num,
    pub(super) output_tokens: Num,
    cache_read_input_tokens: Num,
    cache_creation_input_tokens: Num,
    cache_creation: Option<CacheCreation>,
    server_tool_use: Option<ServerTools>,
    speed: Word,
    inference_geo: Word,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CacheCreation {
    ephemeral_1h_input_tokens: Num,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct ServerTools {
    web_search_requests: Num,
}

/// The two words of `usage` that change the price.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Word {
    #[default]
    Other,
    Fast,
    Us,
}

impl<'de> Deserialize<'de> for Word {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = Text::deserialize(d)?;
        Ok(match &*text.0 {
            "fast" => Word::Fast,
            "us" => Word::Us,
            _ => Word::Other,
        })
    }
}

impl Usage {
    pub(super) fn tokens(&self) -> Tokens {
        let written = self.cache_creation_input_tokens.count();
        let long = self
            .cache_creation
            .as_ref()
            .map_or(0, |c| c.ephemeral_1h_input_tokens.count())
            .min(written);
        Tokens {
            fresh: self.input_tokens.count(),
            cache_read: self.cache_read_input_tokens.count(),
            cache_write: written - long,
            cache_write_long: long,
            output: self.output_tokens.count(),
        }
    }

    pub(super) fn extras(&self) -> Extras {
        Extras {
            fast: self.speed == Word::Fast,
            us_only: self.inference_geo == Word::Us,
            searches: self
                .server_tool_use
                .as_ref()
                .map_or(0, |s| s.web_search_requests.count()),
        }
    }
}

/// What a message's content says about who wrote it. The text itself is never kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Content {
    /// Nothing the user typed: a notice, an empty message.
    #[default]
    Injected,
    /// What the user asked before needs no answer: it was interrupted, or it was a command that
    /// Claude Code runs itself.
    Settled,
    /// Results of the tools the agent used: the turn goes on.
    ToolResult,
    Typed,
}

/// Who wrote `text`, the start of a user message.
fn who_wrote(text: &str) -> Content {
    const SETTLED: [&str; 2] = ["<local-command", "[Request interrupted by user"];
    const INJECTED: [&str; 5] = [
        "<bash-",
        "<system-reminder>",
        "<task-notification",
        "<user-prompt-submit-hook",
        "Caveat: ",
    ];
    let text = text.trim_start();
    let starts = |with: &[&str]| with.iter().any(|p| text.starts_with(p));
    if starts(&SETTLED) {
        Content::Settled
    } else if text.is_empty() || starts(&INJECTED) {
        Content::Injected
    } else {
        Content::Typed
    }
}

impl<'de> Deserialize<'de> for Content {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Block<'a> {
            #[serde(borrow, default, rename = "type")]
            kind: Text<'a>,
            #[serde(borrow, default)]
            text: Text<'a>,
        }
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = Content;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string or a list of blocks")
            }
            fn visit_str<E>(self, v: &str) -> Result<Content, E> {
                Ok(who_wrote(v))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Content, A::Error> {
                let mut content = Content::Injected;
                while let Some(block) = a.next_element::<Block<'_>>()? {
                    let this = match &*block.kind.0 {
                        "tool_result" => Content::ToolResult,
                        "text" => who_wrote(&block.text.0),
                        "image" | "document" => Content::Typed,
                        _ => Content::Injected,
                    };
                    if content != Content::ToolResult && this != Content::Injected {
                        content = this;
                    }
                }
                Ok(content)
            }
            fn visit_map<A: MapAccess<'de>>(self, a: A) -> Result<Content, A::Error> {
                IgnoredAny.visit_map(a)?;
                Ok(Content::Injected)
            }
            fn visit_unit<E>(self) -> Result<Content, E> {
                Ok(Content::Injected)
            }
        }
        d.deserialize_any(V)
    }
}
