//! Numbers for the lines of the history that new output does not change, even once it is full.
//!
//! The engine counts its lines from the screen up, and a full history drops its oldest line for
//! each new one without telling. But it moves its lines without moving their cells, so the
//! address of the cells tells one line from the others: after a piece of output, the line that
//! was the newest of the history is as many lines up as the piece added, and those that did not
//! make the history longer pushed as many out of it.
//!
//! When that line is not found (the history was cleared, or the piece added more lines than it
//! holds), nobody knows how many there were: every line gets a new number, above all the ones
//! given before, so that no number goes from one line to another. The engine uses the cells of
//! dropped lines again, so two things in a single piece can be miscounted: a clear with a
//! screenful of lines after it, and sequences that scroll many lines each, by the thousand. The
//! places found before are then wrong until the next search.
//!
//! A terminal without history has only the numbers of its rows.

use alacritty_terminal::Term;
use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::Processor;

/// Least bytes of a piece of output, for a short history.
const MIN_PIECE: usize = 1_024;

/// The number of the oldest line held, kept up to date as the output comes.
#[derive(Debug)]
pub(crate) struct Numbering {
    /// Lines the history keeps.
    limit: usize,
    first: u64,
    /// Lines in the history after the last piece, and the address of the newest one.
    held: usize,
    newest: usize,
    /// The grid changed its size since then: that line may be on the screen.
    moved: bool,
}

/// The address of the cells of a line: the screen starts at 0 and the history goes up from -1.
fn address<L>(term: &Term<L>, line: i32) -> usize {
    std::ptr::from_ref(&term.grid()[Line(line)][Column(0)]).addr()
}

/// Lines are counted by the hundred thousand at most (`MAX_SCROLLBACK_LINES`).
pub(crate) fn signed(lines: usize) -> i32 {
    i32::try_from(lines).unwrap_or(i32::MAX)
}

impl Numbering {
    pub(crate) fn new(limit: usize) -> Numbering {
        Numbering {
            limit,
            first: 0,
            held: 0,
            newest: 0,
            moved: false,
        }
    }

    /// The number of the oldest line of the history: how many were dropped before it.
    pub(crate) fn first(&self) -> u64 {
        self.first
    }

    /// Feeds `bytes` to `term`, in pieces that cannot fill the history with lines of text.
    pub(crate) fn feed<L: EventListener>(
        &mut self,
        processor: &mut Processor,
        term: &mut Term<L>,
        bytes: &[u8],
    ) {
        for piece in bytes.chunks(self.limit.max(MIN_PIECE)) {
            processor.advance(term, piece);
            self.settle(term);
        }
    }

    /// Counts the lines dropped since the last time.
    pub(crate) fn settle<L>(&mut self, term: &Term<L>) {
        if term.mode().contains(TermMode::ALT_SCREEN) {
            // It has no history, and only a new size moves the other screen's meanwhile.
            return;
        }
        let lines = self.dropped(term).unwrap_or(if self.moved {
            // A new width wrapped the lines again: no number is right, and near is best.
            0
        } else {
            // More than the lines there were, those of the screen included.
            self.limit + term.screen_lines()
        });
        self.first = self.first.saturating_add(lines as u64);
        self.held = term.grid().history_size();
        self.newest = if self.held == 0 { 0 } else { address(term, -1) };
        self.moved = false;
    }

    /// The grid changed its size, which takes lines from the history to the screen or back.
    pub(crate) fn resized<L>(&mut self, term: &Term<L>) {
        self.moved = true;
        self.settle(term);
    }

    /// How many lines the history dropped since the last time, if they can be counted.
    fn dropped<L>(&self, term: &Term<L>) -> Option<usize> {
        let held = term.grid().history_size();
        if self.held == 0 {
            return (held < self.limit || self.limit == 0).then_some(0);
        }
        // From the newest line of the history up, and then down the screen.
        let above = (0..held).find(|&n| address(term, -1 - signed(n)) == self.newest);
        let end = match above {
            Some(added) => self.held + added,
            None if self.moved => {
                let row = (0..term.screen_lines())
                    .find(|&row| address(term, signed(row)) == self.newest)?;
                self.held.checked_sub(row + 1)?
            }
            None => return None,
        };
        end.checked_sub(held)
    }
}
