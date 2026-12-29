//! The search of the scrollback (`Ctrl+Shift+F`): the bar of the focused pane, its matches and
//! when to look for them again.
//!
//! - [`SearchBar`] is the state, pure and tested here; `matches` has the navigation;
//! - `worker` is the `dolf-search` thread, which looks for the text off the UI thread;
//! - `ui` is the wiring in the app: opening, results, highlights and clicks.
//!
//! There is at most one bar, on the focused pane: it closes when another pane takes the focus.
//! With new output the search runs again at most every [`REFRESH`], and only while the bar is
//! open.
//!
//! Security rule S27: the pattern never reaches a session, a file or the log (only lengths and
//! counts do).

mod matches;
#[cfg(test)]
mod tests;
mod ui;
mod worker;

use std::time::{Duration, Instant};

use dolf_session::SessionId;
use dolf_term::{LiteralPattern, MAX_LITERAL_CHARS, MatchPoint, RenderFrame, TextMatch};
use dolf_ui::{FieldLayout, PaneId, SearchHit, TextField, overlay_matches};

pub(crate) use matches::{Matches, Step};
pub(crate) use ui::{BarKey, bar_key};
pub(crate) use worker::{Found, SearchWorker};

/// Least time between the starts of two searches of the same pattern.
const REFRESH: Duration = Duration::from_millis(250);

/// After every line: a search from here starts at the newest match.
const NEWEST: MatchPoint = MatchPoint {
    line: u64::MAX,
    col: u16::MAX,
};

/// Why a search runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    /// The pattern changed: the view goes to its first match.
    Pattern,
    /// The terminal changed: the view stays.
    Output,
}

/// The search bar of a pane.
#[derive(Debug)]
pub(crate) struct SearchBar {
    pub(crate) pane: PaneId,
    pub(crate) session: SessionId,
    pub(crate) field: TextField,
    /// The text as last drawn.
    pub(crate) laid: Option<FieldLayout>,
    pub(crate) hover: Option<SearchHit>,
    pub(crate) pressed: Option<SearchHit>,
    pub(crate) matches: Matches,
    /// Those of the history, while a program has the alternate screen: its lines have other
    /// numbers, and the current match has to be there when the program leaves.
    aside: Option<Matches>,
    pattern: Option<LiteralPattern>,
    /// The number of the search in progress, and why it runs.
    running: Option<(u64, Reason)>,
    /// When the last search started.
    started: Option<Instant>,
    /// The terminal changed since then.
    stale: bool,
}

impl SearchBar {
    /// The bar of `pane`, whose view ends at `anchor`: the first match is looked for from there.
    pub(crate) fn new(pane: PaneId, session: SessionId, anchor: MatchPoint) -> SearchBar {
        SearchBar {
            pane,
            session,
            field: TextField::single_line(MAX_LITERAL_CHARS),
            laid: None,
            hover: None,
            pressed: None,
            matches: Matches::new(anchor),
            aside: None,
            pattern: None,
            running: None,
            started: None,
            stale: false,
        }
    }

    /// The text changed: `true` if there is a new pattern to search. Without one, the matches go.
    pub(crate) fn edited(&mut self) -> bool {
        let pattern = LiteralPattern::new(self.field.text());
        if pattern == self.pattern {
            return false;
        }
        self.pattern = pattern;
        if self.pattern.is_none() {
            self.matches.clear();
            if let Some(history) = &mut self.aside {
                history.clear();
            }
            self.running = None;
            self.stale = false;
        }
        self.pattern.is_some()
    }

    /// The current match and the session it is in.
    pub(crate) fn current(&self) -> Option<(SessionId, TextMatch)> {
        self.matches.current().map(|m| (self.session, m))
    }

    /// The pattern to search, unless there is none.
    pub(crate) fn pattern(&self) -> Option<&LiteralPattern> {
        self.pattern.as_ref()
    }

    /// The search `generation` started at `now`.
    pub(crate) fn begin(&mut self, generation: u64, reason: Reason, now: Instant) {
        self.running = Some((generation, reason));
        self.started = Some(now);
        self.stale = false;
    }

    /// The search could not start: the next change tries again, not the clock.
    pub(crate) fn give_up(&mut self) {
        self.running = None;
        self.stale = false;
    }

    /// Whether a search is in progress.
    #[cfg(debug_assertions)]
    pub(crate) fn is_searching(&self) -> bool {
        self.running.is_some()
    }

    /// Takes the result of a search, if it is the one in progress; why it ran.
    pub(crate) fn on_found(&mut self, found: Found) -> Option<Reason> {
        let (_, reason) = self.running.take_if(|(g, _)| *g == found.generation)?;
        self.show_screen(found.alternate);
        match reason {
            Reason::Pattern => self.matches.found(found.matches, found.truncated),
            Reason::Output => self.matches.refreshed(found.matches, found.truncated),
        }
        Some(reason)
    }

    /// The matches are now those of the alternate screen, or of the history again.
    fn show_screen(&mut self, alternate: bool) {
        match self.aside.take() {
            None if alternate => {
                let other = Matches::new(NEWEST);
                self.aside = Some(std::mem::replace(&mut self.matches, other));
            }
            Some(history) if !alternate => self.matches = history,
            aside => self.aside = aside,
        }
    }

    /// The pane's terminal has new output or another grid.
    pub(crate) fn on_change(&mut self) {
        self.stale = self.pattern.is_some();
    }

    /// When to search again for what changed: never before `now`, nor while a search runs.
    pub(crate) fn due(&self, now: Instant) -> Option<Instant> {
        if !self.stale || self.running.is_some() {
            return None;
        }
        Some(self.started.map_or(now, |at| (at + REFRESH).max(now)))
    }

    /// Paints the visible matches in `frame`, just rendered from `term`. They are looked for on
    /// the screen itself, so they are right even before the search ends.
    pub(crate) fn highlight(&self, term: &dolf_term::Terminal, frame: &mut RenderFrame) {
        if let Some(pattern) = &self.pattern {
            let visible: Vec<TextMatch> = term.visible_matches(pattern);
            let current = self.matches.current();
            overlay_matches(frame, term.first_visible_line(), &visible, current);
        }
    }
}
