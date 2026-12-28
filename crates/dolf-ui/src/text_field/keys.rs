//! What each key does to a [`TextField`].

use std::ops::Range;

use dolf_window::KeyInput;

use super::words::{next_boundary, prev_boundary, word_left, word_right};
use super::{FieldLayout, TextField};

// Virtual-key codes (winuser.h).
pub(super) const VK_BACK: u16 = 0x08;
pub(super) const VK_RETURN: u16 = 0x0D;
pub(super) const VK_END: u16 = 0x23;
pub(super) const VK_HOME: u16 = 0x24;
pub(super) const VK_LEFT: u16 = 0x25;
pub(super) const VK_UP: u16 = 0x26;
pub(super) const VK_RIGHT: u16 = 0x27;
pub(super) const VK_DOWN: u16 = 0x28;
pub(super) const VK_INSERT: u16 = 0x2D;
pub(super) const VK_DELETE: u16 = 0x2E;
pub(super) const VK_A: u16 = 0x41;
pub(super) const VK_C: u16 = 0x43;
pub(super) const VK_V: u16 = 0x56;
pub(super) const VK_X: u16 = 0x58;

/// What a key did to the field, or asks the caller to do with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldKey {
    /// Not a key of the field: the caller may use it (Enter, Esc, a shortcut, a character key,
    /// whose text arrives with [`TextField::insert`]).
    Ignored,
    /// The key was the field's; the text is the same (the caret or the selection may have moved).
    Moved,
    /// The text changed.
    Edited,
    /// Put [`TextField::selected`] on the clipboard.
    Copy,
    /// As `Copy`, then [`TextField::delete_selection`].
    Cut,
    /// [`TextField::insert`] the clipboard's text.
    Paste,
}

impl TextField {
    /// A key-down. `layout` is the field as last drawn, for the moves between lines.
    pub fn on_key(&mut self, key: &KeyInput, layout: Option<&FieldLayout>) -> FieldKey {
        let m = key.mods;
        if m.alt || m.alt_gr {
            return FieldKey::Ignored;
        }
        match (key.vk, m.ctrl) {
            (VK_LEFT, ctrl) => {
                let to = match self.selection().filter(|_| !m.shift) {
                    // Without Shift, a move first drops the selection at its edge.
                    Some(sel) if !ctrl => sel.start,
                    _ if ctrl => word_left(&self.text, self.cursor),
                    _ => prev_boundary(&self.text, self.cursor),
                };
                self.move_to(to, m.shift)
            }
            (VK_RIGHT, ctrl) => {
                let to = match self.selection().filter(|_| !m.shift) {
                    Some(sel) if !ctrl => sel.end,
                    _ if ctrl => word_right(&self.text, self.cursor),
                    _ => next_boundary(&self.text, self.cursor),
                };
                self.move_to(to, m.shift)
            }
            (VK_HOME, true) => self.move_to(0, m.shift),
            (VK_END, true) => self.move_to(self.text.len(), m.shift),
            (VK_HOME, false) => {
                let to = match layout.filter(|l| l.shows(self)) {
                    Some(l) => l.line_start(self.cursor),
                    None => self.hard_line().start,
                };
                self.move_to(to, m.shift)
            }
            (VK_END, false) => {
                let to = match layout.filter(|l| l.shows(self)) {
                    Some(l) => l.line_end(self.cursor),
                    None => self.hard_line().end,
                };
                self.move_to(to, m.shift)
            }
            (VK_UP | VK_DOWN, false) if self.multiline => {
                self.move_line(key.vk == VK_UP, m.shift, layout)
            }
            (VK_BACK, ctrl) => {
                let from = if ctrl {
                    word_left(&self.text, self.cursor)
                } else {
                    prev_boundary(&self.text, self.cursor)
                };
                self.erase(from..self.cursor)
            }
            (VK_DELETE, false) if m.shift => FieldKey::Cut,
            (VK_DELETE, ctrl) => {
                let to = if ctrl {
                    word_right(&self.text, self.cursor)
                } else {
                    next_boundary(&self.text, self.cursor)
                };
                self.erase(self.cursor..to)
            }
            (VK_RETURN, false) if self.multiline && m.shift => {
                if self.insert("\n") {
                    FieldKey::Edited
                } else {
                    FieldKey::Moved
                }
            }
            (VK_A, true) if !m.shift => {
                self.select_all();
                FieldKey::Moved
            }
            // With Shift too: the terminal's own copy and paste.
            (VK_C, true) => FieldKey::Copy,
            (VK_X, true) if !m.shift => FieldKey::Cut,
            (VK_V, true) => FieldKey::Paste,
            (VK_INSERT, true) if !m.shift => FieldKey::Copy,
            (VK_INSERT, false) if m.shift => FieldKey::Paste,
            _ => FieldKey::Ignored,
        }
    }

    /// The line between two line breaks that holds the caret, wrapped or not.
    fn hard_line(&self) -> Range<usize> {
        let (before, after) = self.text.split_at(self.cursor);
        let start = before.rfind('\n').map_or(0, |i| i + 1);
        let end = after
            .find('\n')
            .map_or(self.text.len(), |i| self.cursor + i);
        start..end
    }

    fn move_to(&mut self, to: usize, extend: bool) -> FieldKey {
        self.set_caret(to, extend);
        FieldKey::Moved
    }

    /// `Up` or `Down`: the caret goes to the line above or below, as near as it can to the
    /// column it had; past the first or last line, to the start or end of the text.
    fn move_line(&mut self, up: bool, extend: bool, layout: Option<&FieldLayout>) -> FieldKey {
        // Without a layout of this text (not drawn yet) there are no lines to cross.
        let Some(layout) = layout.filter(|l| l.shows(self)) else {
            return FieldKey::Moved;
        };
        let x = self.goal_x.unwrap_or_else(|| layout.x_of(self.cursor));
        let to = layout
            .index_on_next_line(self.cursor, up, x)
            .unwrap_or(if up { 0 } else { self.text.len() });
        self.set_caret(to, extend);
        self.goal_x = Some(x);
        FieldKey::Moved
    }

    /// Deletes the selection, or `range` without one.
    fn erase(&mut self, range: Range<usize>) -> FieldKey {
        if self.delete_selection() {
            return FieldKey::Edited;
        }
        if range.is_empty() {
            return FieldKey::Moved;
        }
        self.delete(range);
        FieldKey::Edited
    }
}
