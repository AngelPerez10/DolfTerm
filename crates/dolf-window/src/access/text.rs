//! The text of a terminal pane, as the app publishes it, and the ways through it that UI
//! Automation asks for. Without Win32.
//!
//! A range of a client lives longer than the text it was taken from, so it is kept as two
//! [`AccessSpot`]s, whose lines have numbers that do not change when new output pushes them up.
//! For each call they are turned into places of a [`Document`], which counts the characters of
//! the text as it is now, the ends of its lines included.

use std::fmt;

pub(super) mod document;

pub(super) use document::{Document, Unit};

/// A place in the text of a pane: before the character at the column `col` of a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct AccessSpot {
    pub line: u64,
    pub col: u16,
}

/// A row of the pane, without the blanks at its end: but for those up to the cursor, and for all
/// of them if the next row goes on with it.
#[derive(Clone, PartialEq, Eq)]
pub struct AccessLine {
    /// Its number: greater than the one of the row above, and its own while it moves.
    pub number: u64,
    pub text: String,
    /// Where each character begins, as a byte of `text` and as a column, in order.
    pub starts: Vec<(usize, u16)>,
    /// The column after the last character.
    pub end: u16,
    /// The next row goes on with this one, which was too long.
    pub wraps: bool,
}

impl AccessLine {
    /// Where the character `at` begins as a byte of the text, or where the text ends.
    fn byte(&self, at: usize) -> usize {
        self.starts
            .get(at)
            .map_or(self.text.len(), |&(byte, _)| byte)
    }

    /// The column of the character `at`, or the one after the last.
    fn column(&self, at: usize) -> u16 {
        self.starts.get(at).map_or(self.end, |&(_, col)| col)
    }
}

/// What a pane shows: its rows from the first one, which is at the top.
#[derive(Clone, PartialEq)]
pub struct AccessText {
    pub lines: Vec<AccessLine>,
    /// Where the cursor is, if it is in view.
    pub cursor: Option<AccessSpot>,
    /// The selected text, from its first place to the one after its last character; a piece for
    /// each row of a block. None without a selection.
    pub selection: Vec<(AccessSpot, AccessSpot)>,
    /// The top-left corner of the first row and the size of a cell, in DIPs.
    pub origin: (f32, f32),
    pub cell: (f32, f32),
    /// Columns of the pane: with others, the same text is in other rows.
    pub columns: u16,
    /// How many characters the user has typed in the pane: a screen reader says each one as it
    /// is typed, so what they make appear is not said again.
    pub typed: u64,
    /// How many keys the user has pressed in the pane, those included and whatever they do.
    pub keys: u64,
    /// A full-screen program is running.
    pub alternate: bool,
    /// What shows is the end of the output, not the history.
    pub live: bool,
}

/// Never the text (D24, S27).
impl fmt::Debug for AccessLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessLine")
            .field("number", &self.number)
            .field("chars", &self.starts.len())
            .field("wraps", &self.wraps)
            .finish_non_exhaustive()
    }
}

/// Never the text (D24, S27).
impl fmt::Debug for AccessText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessText")
            .field("lines", &self.lines.len())
            .field("cursor", &self.cursor)
            .field("alternate", &self.alternate)
            .field("live", &self.live)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
pub(super) mod tests;
