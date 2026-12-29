//! The visible text for who reads it instead of looking at it (a screen reader): the lines as
//! they are on the screen, where each character is, the cursor and the selection.
//!
//! The lines have the numbers of the search ([`MatchPoint`]): the number of a line stays with it
//! while new output pushes it up. Hidden text (SGR 8) reads as the blanks it looks like.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Column;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::{Cell, Flags};

use crate::numbering::signed;
use crate::search::MatchPoint;
use crate::terminal::Terminal;

/// The visible lines, without the empty ones after the last text and the cursor. Never without
/// one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub lines: Vec<PageLine>,
    /// Where the cursor is, if it is in view and the program shows it. There is a character
    /// there, a blank at least.
    pub cursor: Option<MatchPoint>,
    /// The selected cells that are in view, from the first to the one after the last: a piece
    /// for each row of a block. None without a selection.
    pub selection: Vec<(MatchPoint, MatchPoint)>,
    /// A full-screen program is running (the alternate screen).
    pub alternate: bool,
    /// The view is at the end of the output, not scrolled up into the history.
    pub live: bool,
}

/// A line of a [`Page`], without the blanks at its end: but for those up to the cursor, and for
/// all of them if the next line goes on with it.
#[derive(Clone, PartialEq, Eq)]
pub struct PageLine {
    pub number: u64,
    pub text: String,
    /// Where each character begins, as a byte of `text` and as a column. Marks that combine with
    /// a character go with it.
    pub starts: Vec<(usize, u16)>,
    /// The column after the last character.
    pub end: u16,
    /// The next line goes on with this one, which filled its row.
    pub wraps: bool,
}

/// Only its length: it is what the user has on the screen (D24).
impl std::fmt::Debug for PageLine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageLine")
            .field("number", &self.number)
            .field("chars", &self.starts.len())
            .field("wraps", &self.wraps)
            .finish_non_exhaustive()
    }
}

fn column(col: usize) -> u16 {
    u16::try_from(col).unwrap_or(u16::MAX)
}

/// What a cell shows: a blank for a tab and for what is hidden.
fn shown(cell: &Cell) -> char {
    if cell.c == '\t' || cell.flags.contains(Flags::HIDDEN) {
        ' '
    } else {
        cell.c
    }
}

/// Most combining marks copied of one character; no writing needs so many.
const MAX_MARKS: usize = 16;

impl Terminal {
    /// The visible text, line by line.
    #[must_use]
    pub fn page(&self) -> Page {
        let term = self.engine();
        let grid = term.grid();
        let offset = grid.display_offset();
        let first = self.first_visible_line();
        let at = self.cursor();
        let row = usize::from(at.row) + offset;
        let in_view = row < grid.screen_lines() && term.mode().contains(TermMode::SHOW_CURSOR);
        let cursor = in_view.then(|| MatchPoint {
            line: first.saturating_add(row as u64),
            col: at.col,
        });
        let mut lines: Vec<PageLine> = (0..grid.screen_lines())
            .map(|row| {
                let number = first.saturating_add(row as u64);
                let keep = cursor.filter(|c| c.line == number).map(|c| c.col);
                self.page_line(row, number, keep)
            })
            .collect();
        let used = lines
            .iter()
            .rposition(|l| !l.starts.is_empty())
            .unwrap_or(0);
        lines.truncate(used + 1);
        if let Some(last) = lines.last_mut() {
            last.wraps = false;
        }
        Page {
            lines,
            cursor,
            selection: self.visible_selection(first),
            alternate: term.mode().contains(TermMode::ALT_SCREEN),
            live: offset == 0,
        }
    }

    /// The visible row `row`, with its blanks up to the column `keep` included.
    fn page_line(&self, row: usize, number: u64, keep: Option<u16>) -> PageLine {
        let grid = self.engine().grid();
        let index = self.scrollback_len() - grid.display_offset() + row;
        let line = &grid[self.engine_line(index)];
        let (mut text, mut starts) = (String::new(), Vec::new());
        let wraps = self.wraps(index);
        // As long as the last character that is not a blank, or the one under the cursor. If the
        // next line goes on with this one, all of it.
        let (mut bytes, mut chars, mut end) = (0, 0, 0);
        for col in 0..grid.columns() {
            let cell = &line[Column(col)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let width = 1 + u16::from(cell.flags.contains(Flags::WIDE_CHAR));
            let next = column(col).saturating_add(width);
            starts.push((text.len(), column(col)));
            let c = shown(cell);
            text.push(c);
            if !cell.flags.contains(Flags::HIDDEN) {
                text.extend(cell.zerowidth().into_iter().flatten().take(MAX_MARKS));
            }
            if wraps || c != ' ' || keep.is_some_and(|keep| column(col) <= keep) {
                (bytes, chars, end) = (text.len(), starts.len(), next);
            }
        }
        text.truncate(bytes);
        starts.truncate(chars);
        PageLine {
            number,
            text,
            starts,
            end,
            wraps,
        }
    }

    /// The part of the selection that is in view, whose first line is `first`.
    fn visible_selection(&self, first: u64) -> Vec<(MatchPoint, MatchPoint)> {
        let term = self.engine();
        let Some(range) = term.selection.as_ref().and_then(|s| s.to_range(term)) else {
            return Vec::new();
        };
        let grid = term.grid();
        let top = -signed(grid.display_offset());
        let bottom = top + signed(grid.screen_lines()) - 1;
        if range.end.line.0 < top || range.start.line.0 > bottom {
            return Vec::new();
        }
        let place = |line: i32, col: u16| MatchPoint {
            line: first.saturating_add(u64::from((line - top).unsigned_abs())),
            col,
        };
        let start = if range.start.line.0 < top {
            place(top, 0)
        } else {
            place(range.start.line.0, column(range.start.column.0))
        };
        let end = if range.end.line.0 > bottom {
            place(bottom, column(grid.columns()))
        } else {
            place(range.end.line.0, column(range.end.column.0 + 1))
        };
        if !range.is_block {
            return vec![(start, end)];
        }
        let sides = (column(range.start.column.0), column(range.end.column.0 + 1));
        (start.line..=end.line)
            .map(|line| {
                let at = |col| MatchPoint { line, col };
                (at(sides.0), at(sides.1))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
