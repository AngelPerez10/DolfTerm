//! The reusable text field: its text, caret, selection and IME composition, and what each click
//! does to them (`keys` has the keys). [`FieldLayout`] places it on a `Canvas`.
//!
//! Security rule S27: what the user types here is only ever drawn. It is never logged (the
//! `Debug` output prints lengths and positions, D45), never saved and never sent to a session.
//! What comes in (typed, committed by the IME or pasted) loses its control characters and
//! those that nobody sees or that reorder the rest, and is cut at the field's limit.
//!
//! Every position is a byte offset on a grapheme boundary: moving, selecting and deleting never
//! split what the user sees as one character.

mod keys;
mod layout;
#[cfg(test)]
mod tests;
mod words;

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::composition::Composition;

pub use keys::FieldKey;
pub use layout::{FieldLayout, FieldPaint, FieldView};
use words::word_at;

/// A text field of one line or several, with a limit of characters.
#[derive(Clone, PartialEq)]
pub struct TextField {
    text: String,
    /// The caret, and the other end of the selection (equal to it without one).
    cursor: usize,
    anchor: usize,
    multiline: bool,
    max_chars: usize,
    /// The IME's provisional text, shown at the caret; never part of `text` until confirmed.
    composition: Option<Composition>,
    /// The left button went down in the field and is still held: moves extend the selection.
    dragging: bool,
    /// The column (DIPs) `Up` and `Down` keep while they cross shorter lines.
    goal_x: Option<f32>,
}

/// Only lengths and positions (S27, D45): never the text.
impl std::fmt::Debug for TextField {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextField")
            .field("len", &self.text.len())
            .field("cursor", &self.cursor)
            .field("anchor", &self.anchor)
            .field("multiline", &self.multiline)
            .field("max_chars", &self.max_chars)
            .field("composing", &self.composition.is_some())
            .finish_non_exhaustive()
    }
}

/// Characters that never enter a field, besides the controls: those that reorder what is shown,
/// and those that nobody sees. A pasted prompt could tell an agent with them what the user does
/// not know. The joiners stay: words and emoji are written with them.
fn is_deceptive(c: char) -> bool {
    matches!(
        c,
        // Reorder.
        '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        // Are not seen.
        | '\u{180e}' | '\u{200b}' | '\u{2060}'..='\u{2064}' | '\u{206a}'..='\u{206f}'
        | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}'
    )
}

/// `raw` as a field may hold it: line breaks (`\r\n`, `\r`, `\n`) become one `\n`, or a space in
/// a field of one line; a tab becomes a space; the other controls go, and so does what
/// [`is_deceptive`].
fn sanitize(raw: &str, multiline: bool) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' | '\n' => {
                if c == '\r' && chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(if multiline { '\n' } else { ' ' });
            }
            '\t' => out.push(' '),
            c if c.is_control() || is_deceptive(c) => {}
            c => out.push(c),
        }
    }
    out
}

impl TextField {
    /// An empty field of one line that holds at most `max_chars` characters.
    #[must_use]
    pub fn single_line(max_chars: usize) -> TextField {
        TextField::new(false, max_chars)
    }

    /// An empty field of several lines (`Shift+Enter` breaks the line) that holds at most
    /// `max_chars` characters.
    #[must_use]
    pub fn multi_line(max_chars: usize) -> TextField {
        TextField::new(true, max_chars)
    }

    fn new(multiline: bool, max_chars: usize) -> TextField {
        TextField {
            text: String::new(),
            cursor: 0,
            anchor: 0,
            multiline,
            max_chars,
            composition: None,
            dragging: false,
            goal_x: None,
        }
    }

    /// The confirmed text (without the IME's provisional text).
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether the field holds no confirmed text.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The caret's position in [`TextField::text`], in bytes.
    #[must_use]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The selected range of [`TextField::text`], if any.
    #[must_use]
    pub fn selection(&self) -> Option<Range<usize>> {
        let (a, b) = (self.cursor.min(self.anchor), self.cursor.max(self.anchor));
        (a < b).then_some(a..b)
    }

    /// The selected text (empty without a selection).
    #[must_use]
    pub fn selected(&self) -> &str {
        self.selection()
            .and_then(|r| self.text.get(r))
            .unwrap_or_default()
    }

    /// The IME's provisional text, while it composes.
    #[must_use]
    pub fn composition(&self) -> Option<&Composition> {
        self.composition.as_ref()
    }

    /// Whether the left button is held since a press in the field.
    #[must_use]
    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    /// Empties the field; `true` if it held text.
    pub fn clear(&mut self) -> bool {
        let had = !self.text.is_empty();
        self.text.clear();
        self.composition = None;
        self.set_caret(0, false);
        had
    }

    /// Selects the whole text, with the caret at its end.
    pub fn select_all(&mut self) {
        self.set_caret(self.text.len(), false);
        self.anchor = 0;
    }

    /// Puts `raw` (typed, confirmed by the IME or pasted) in place of the selection, without
    /// its controls and cut at the field's limit (never inside a character). `true` if the text
    /// changed.
    pub fn insert(&mut self, raw: &str) -> bool {
        let clean = sanitize(raw, self.multiline);
        if clean.is_empty() {
            return false;
        }
        let mut changed = self.delete_selection();
        let mut room = self.max_chars.saturating_sub(self.text.chars().count());
        let mut fits = 0;
        for g in clean.graphemes(true) {
            let chars = g.chars().count();
            if chars > room {
                break;
            }
            room -= chars;
            fits += g.len();
        }
        let added = clean.get(..fits).unwrap_or_default();
        if !added.is_empty() {
            self.text.insert_str(self.cursor, added);
            let end = self.cursor + added.len();
            self.set_caret(self.snap(end), false);
            changed = true;
        }
        changed
    }

    /// Deletes the selected text; `true` if there was some.
    pub fn delete_selection(&mut self) -> bool {
        match self.selection() {
            Some(range) => {
                self.delete(range);
                true
            }
            None => false,
        }
    }

    /// Shows the IME's provisional text at the caret, in place of the selection; an empty one
    /// removes it. Only [`TextField::insert`] puts text in the field.
    pub fn set_composition(&mut self, composition: Option<Composition>) {
        self.composition = composition.filter(|c| !c.text.is_empty());
        if self.composition.is_some() {
            self.delete_selection();
        }
    }

    /// The left button went down at `p` (DIPs) on the field drawn as `layout`: the caret goes
    /// there (extending the selection with `Shift`); a double click selects the word and a
    /// triple click everything.
    pub fn on_down(&mut self, p: (f32, f32), clicks: u8, shift: bool, layout: &FieldLayout) {
        let at = self.snap(layout.index_at(p));
        self.dragging = clicks <= 1;
        match clicks {
            0 | 1 => self.set_caret(at, shift),
            2 => {
                let word = word_at(&self.text, at);
                self.set_caret(word.end, false);
                self.anchor = word.start;
            }
            _ => self.select_all(),
        }
    }

    /// The pointer moved to `p` with the button held since a press in the field; `true` if the
    /// selection changed.
    pub fn on_drag(&mut self, p: (f32, f32), layout: &FieldLayout) -> bool {
        if !self.dragging {
            return false;
        }
        let at = self.snap(layout.index_at(p));
        let moved = at != self.cursor;
        self.set_caret(at, true);
        moved
    }

    /// The left button went up, or the press was cancelled.
    pub fn end_drag(&mut self) {
        self.dragging = false;
    }

    /// The nearest grapheme boundary from `at` on.
    fn snap(&self, at: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .find(|&i| i >= at)
            .unwrap_or(self.text.len())
    }

    fn set_caret(&mut self, at: usize, extend: bool) {
        self.cursor = at;
        if !extend {
            self.anchor = at;
        }
        self.goal_x = None;
    }

    fn delete(&mut self, range: Range<usize>) {
        let start = range.start;
        self.text.replace_range(range, "");
        // What followed may join the character before the gap (a combining mark).
        let at = self.snap(start);
        self.set_caret(at, false);
    }
}
