//! Where a field's caret may stop: the grapheme boundaries, and the words between them.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// What kind of character a grapheme is, to move by words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Other,
}

fn class(grapheme: &str) -> Class {
    match grapheme.chars().next() {
        Some(c) if c.is_whitespace() => Class::Space,
        Some(c) if c.is_alphanumeric() || c == '_' => Class::Word,
        Some(_) => Class::Other,
        None => Class::Space,
    }
}

/// The grapheme boundary before `at` (0 at the start).
pub(super) fn prev_boundary(text: &str, at: usize) -> usize {
    text.get(..at)
        .and_then(|t| t.grapheme_indices(true).next_back())
        .map_or(0, |(i, _)| i)
}

/// The grapheme boundary after `at` (the length at the end).
pub(super) fn next_boundary(text: &str, at: usize) -> usize {
    text.get(at..)
        .and_then(|t| t.graphemes(true).next())
        .map_or(text.len(), |g| at + g.len())
}

/// Where `Ctrl+Left` goes from `at`: the start of the word there or before it.
pub(super) fn word_left(text: &str, at: usize) -> usize {
    let mut graphemes = text
        .get(..at)
        .unwrap_or_default()
        .grapheme_indices(true)
        .rev()
        .skip_while(|(_, g)| class(g) == Class::Space);
    let Some((mut start, first)) = graphemes.next() else {
        return 0;
    };
    let kind = class(first);
    for (i, _) in graphemes.take_while(|(_, g)| class(g) == kind) {
        start = i;
    }
    start
}

/// Where `Ctrl+Right` goes from `at`: the start of the next word.
pub(super) fn word_right(text: &str, at: usize) -> usize {
    let rest = text.get(at..).unwrap_or_default();
    let mut graphemes = rest.graphemes(true).peekable();
    let mut len = 0;
    if let Some(kind) = graphemes.peek().map(|g| class(g)) {
        while let Some(g) = graphemes.next_if(|g| class(g) == kind) {
            len += g.len();
        }
    }
    for g in graphemes.take_while(|g| class(g) == Class::Space) {
        len += g.len();
    }
    at + len
}

/// The run of graphemes of the same kind around `at` (what a double click selects); the last
/// one at the end of the text.
pub(super) fn word_at(text: &str, at: usize) -> Range<usize> {
    let inside = if at >= text.len() {
        prev_boundary(text, text.len())
    } else {
        at
    };
    let Some(kind) = text
        .get(inside..)
        .and_then(|t| t.graphemes(true).next())
        .map(class)
    else {
        return 0..0;
    };
    let mut start = inside;
    for (i, _) in text
        .get(..inside)
        .unwrap_or_default()
        .grapheme_indices(true)
        .rev()
        .take_while(|(_, g)| class(g) == kind)
    {
        start = i;
    }
    let len: usize = text
        .get(inside..)
        .unwrap_or_default()
        .graphemes(true)
        .take_while(|g| class(g) == kind)
        .map(str::len)
        .sum();
    start..inside + len
}
