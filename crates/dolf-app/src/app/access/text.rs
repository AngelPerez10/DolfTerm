//! What a terminal pane shows, for the clients that read it (ARCHITECTURE.md §4.20).

use dolf_term::{MatchPoint, Page, PageLine};
use dolf_window::{AccessLine, AccessSpot, AccessText};

/// Where the text of a pane is drawn, in DIPs, and what the pane knows besides its page.
#[derive(Debug, Clone, Copy)]
pub(super) struct Place {
    pub(super) origin: (f32, f32),
    pub(super) cell: (f32, f32),
    pub(super) columns: u16,
    pub(super) typed: u64,
    pub(super) keys: u64,
}

fn spot(at: MatchPoint) -> AccessSpot {
    AccessSpot {
        line: at.line,
        col: at.col,
    }
}

fn line(l: PageLine) -> AccessLine {
    AccessLine {
        number: l.number,
        text: l.text,
        starts: l.starts,
        end: l.end,
        wraps: l.wraps,
    }
}

/// `page` drawn at `place`; nothing without a page (the session has not started).
pub(super) fn text(page: Option<Page>, place: Place) -> AccessText {
    let mut text = AccessText {
        lines: Vec::new(),
        cursor: None,
        selection: Vec::new(),
        origin: place.origin,
        cell: place.cell,
        columns: place.columns,
        typed: place.typed,
        keys: place.keys,
        alternate: false,
        live: true,
    };
    if let Some(page) = page {
        text.lines = page.lines.into_iter().map(line).collect();
        text.cursor = page.cursor.map(spot);
        let piece = |(from, to)| (spot(from), spot(to));
        text.selection = page.selection.into_iter().map(piece).collect();
        text.alternate = page.alternate;
        text.live = page.live;
    }
    text
}
