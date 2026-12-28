//! What the attributes of a file mean for its content.

use gix_attributes::StateRef;

use crate::config::Config;
use crate::content::Eol;

/// The attributes that are asked for.
pub(super) const NAMES: [&str; 7] = [
    "text",
    "crlf",
    "eol",
    "diff",
    "filter",
    "ident",
    "working-tree-encoding",
];

/// Something other than the ends of line that git does to a file before storing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Filter {
    None,
    /// Git LFS stores a pointer to the content.
    Lfs,
    /// A program, that is never run, or something that is not done here.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rules {
    pub(crate) eol: Eol,
    /// `Some` if the attributes say whether its lines are compared.
    pub(crate) text: Option<bool>,
    pub(crate) filter: Filter,
    /// `$Id$` is written with the id of the file.
    pub(crate) ident: bool,
}

impl Rules {
    /// `states` are those of [`NAMES`], in the same order.
    pub(super) fn new(states: [StateRef<'_>; NAMES.len()], config: &Config) -> Self {
        let [text, crlf, eol, diff, filter, ident, encoding] = states;
        Self {
            eol: ends(text, crlf, eol, config),
            text: match diff {
                StateRef::Set => Some(true),
                StateRef::Unset => Some(false),
                _ => None,
            },
            filter: match (program(value(filter), config), value(encoding)) {
                (_, Some(encoding)) if !encoding.eq_ignore_ascii_case(b"utf-8") => Filter::Other,
                (filter, _) => filter,
            },
            ident: ident == StateRef::Set,
        }
    }
}

fn program(name: Option<&[u8]>, config: &Config) -> Filter {
    let Some(name) = name.and_then(|n| std::str::from_utf8(n).ok()) else {
        return Filter::None;
    };
    // One without a program does nothing.
    match name {
        _ if !config.has_filter(name) => Filter::None,
        "lfs" => Filter::Lfs,
        _ => Filter::Other,
    }
}

/// Whether git turns CRLF into LF. `crlf` is the old name of `text`.
fn ends(text: StateRef<'_>, crlf: StateRef<'_>, eol: StateRef<'_>, config: &Config) -> Eol {
    let own = |state| match state {
        StateRef::Set => Some(Eol::Text),
        StateRef::Unset => Some(Eol::Keep),
        _ => match value(state) {
            Some(b"auto") => Some(Eol::Auto),
            Some(b"input") => Some(Eol::Text),
            _ => None,
        },
    };
    let says_eol = matches!(value(eol), Some(b"lf" | b"crlf"));
    match (own(text).or_else(|| own(crlf)), config.crlf) {
        (Some(own), _) => own,
        (None, _) if says_eol => Eol::Text,
        (None, Some(true)) => Eol::Auto,
        (None, Some(false)) => Eol::Keep,
        (None, None) => Eol::Unknown,
    }
}

fn value(state: StateRef<'_>) -> Option<&[u8]> {
    match state {
        StateRef::Value(value) => Some(value.as_bstr()),
        _ => None,
    }
}
