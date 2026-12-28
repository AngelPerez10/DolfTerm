//! The matches of a search and the current one: which one Next and Previous go to, and the count
//! the bar shows.

use dolf_term::{MatchPoint, TextMatch};

/// Where to go from the current match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// The next match: back in the history.
    Older,
    /// The previous one: towards the live screen.
    Newer,
}

/// The result of the last search.
#[derive(Debug)]
pub(crate) struct Matches {
    /// From the newest to the oldest.
    list: Vec<TextMatch>,
    /// There may be more than `list` holds.
    truncated: bool,
    /// Index into `list`.
    current: Option<usize>,
    /// Where the search starts from: the first match shown is the newest one from here back.
    anchor: MatchPoint,
    /// A search of the current pattern ended.
    searched: bool,
}

impl Matches {
    /// Nothing searched yet; the first search starts at `anchor`.
    pub(crate) fn new(anchor: MatchPoint) -> Matches {
        Matches {
            list: Vec::new(),
            truncated: false,
            current: None,
            anchor,
            searched: false,
        }
    }

    /// Forgets the matches (there is no pattern); the next search starts where this one was.
    pub(crate) fn clear(&mut self) {
        *self = Matches::new(self.anchor);
    }

    /// The matches of a new pattern: the current one is the newest from the anchor back, else
    /// the newest of all.
    pub(crate) fn found(&mut self, list: Vec<TextMatch>, truncated: bool) {
        self.replace(list, truncated);
        let from_anchor = self.list.iter().position(|m| m.start <= self.anchor);
        self.current = from_anchor.or((!self.list.is_empty()).then_some(0));
        self.move_anchor();
    }

    /// The matches of the same pattern after new output: the current one stays where it is, or
    /// becomes the nearest one back from it.
    pub(crate) fn refreshed(&mut self, list: Vec<TextMatch>, truncated: bool) {
        let kept = self.current();
        self.replace(list, truncated);
        let Some(kept) = kept else {
            // Nothing was found before: the first ones are as those of a new pattern.
            let list = std::mem::take(&mut self.list);
            self.found(list, truncated);
            return;
        };
        let same = self.list.iter().position(|m| m.start <= kept.start);
        self.current = same.or(self.list.len().checked_sub(1));
        self.move_anchor();
    }

    fn replace(&mut self, list: Vec<TextMatch>, truncated: bool) {
        self.list = list;
        self.truncated = truncated;
        self.searched = true;
        self.current = None;
    }

    fn move_anchor(&mut self) {
        if let Some(current) = self.current() {
            self.anchor = current.start;
        }
    }

    /// Goes to the next or the previous match, wrapping; the new current one, if there is any.
    pub(crate) fn step(&mut self, step: Step) -> Option<TextMatch> {
        let last = self.list.len().checked_sub(1)?;
        let next = match (self.current, step) {
            (None, _) => 0,
            (Some(i), Step::Older) if i >= last => 0,
            (Some(i), Step::Older) => i + 1,
            (Some(0), Step::Newer) => last,
            (Some(i), Step::Newer) => i - 1,
        };
        self.current = Some(next);
        self.move_anchor();
        self.current()
    }

    pub(crate) fn current(&self) -> Option<TextMatch> {
        self.current.and_then(|i| self.list.get(i).copied())
    }

    /// The position of the current match, from 1 (the newest), and how many there are.
    pub(crate) fn position(&self) -> (usize, usize) {
        (self.current.map_or(0, |i| i + 1), self.list.len())
    }

    /// "3 of 27", "No results", or nothing before the first search ends.
    pub(crate) fn label(&self) -> String {
        match self.position() {
            _ if !self.searched => String::new(),
            (_, 0) => "No results".to_owned(),
            (at, all) => {
                let more = if self.truncated { "+" } else { "" };
                format!("{at} of {all}{more}")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: u64) -> TextMatch {
        let start = MatchPoint { line, col: 2 };
        TextMatch {
            start,
            end: MatchPoint { col: 4, ..start },
        }
    }

    fn list(lines: &[u64]) -> Vec<TextMatch> {
        lines.iter().map(|&l| at(l)).collect()
    }

    fn bottom(line: u64) -> MatchPoint {
        MatchPoint {
            line,
            col: u16::MAX,
        }
    }

    fn line(m: &Matches) -> Option<u64> {
        m.current().map(|m| m.start.line)
    }

    #[test]
    fn the_first_match_is_the_newest_from_the_view_back() {
        let mut m = Matches::new(bottom(50));
        assert_eq!(m.label(), "");
        m.found(list(&[90, 50, 20, 3]), false);
        assert_eq!((line(&m), m.label().as_str()), (Some(50), "2 of 4"));
        // None from there back: the newest of all.
        let mut m = Matches::new(bottom(1));
        m.found(list(&[90, 50]), false);
        assert_eq!(line(&m), Some(90));
    }

    #[test]
    fn next_goes_back_in_the_history_and_wraps() {
        let mut m = Matches::new(bottom(99));
        assert_eq!(m.step(Step::Older), None, "nothing to go to");
        m.found(list(&[90, 50, 20]), false);
        let lines: Vec<_> = (0..4)
            .map(|_| m.step(Step::Older).map(|m| m.start.line))
            .collect();
        assert_eq!(lines, [Some(50), Some(20), Some(90), Some(50)]);
        assert_eq!(m.step(Step::Newer).map(|m| m.start.line), Some(90));
        assert_eq!(m.step(Step::Newer).map(|m| m.start.line), Some(20));
    }

    #[test]
    fn a_longer_pattern_stays_on_the_same_match() {
        let mut m = Matches::new(bottom(99));
        m.found(list(&[90, 50, 20]), false);
        m.step(Step::Older);
        // The next letter: fewer matches, and line 50 is still one.
        m.found(list(&[50, 20]), false);
        assert_eq!((line(&m), m.label().as_str()), (Some(50), "1 of 2"));
        // Without results, and back.
        m.found(Vec::new(), false);
        assert_eq!((line(&m), m.label().as_str()), (None, "No results"));
        m.found(list(&[90, 50, 20]), false);
        assert_eq!(line(&m), Some(50));
    }

    #[test]
    fn new_output_keeps_the_current_match() {
        let mut m = Matches::new(bottom(99));
        m.found(list(&[90, 50, 20]), false);
        m.step(Step::Older);
        m.refreshed(list(&[120, 110, 90, 50, 20]), false);
        assert_eq!((line(&m), m.label().as_str()), (Some(50), "4 of 5"));
        // Its line is gone: the nearest one back, else the oldest left.
        m.refreshed(list(&[120, 20]), false);
        assert_eq!(line(&m), Some(20));
        m.refreshed(list(&[120, 110]), false);
        assert_eq!(line(&m), Some(110));
        m.refreshed(Vec::new(), false);
        assert_eq!(line(&m), None);
    }

    #[test]
    fn a_cut_list_says_there_are_more() {
        let mut m = Matches::new(bottom(99));
        m.found(list(&[90, 50]), true);
        assert_eq!(m.label(), "1 of 2+");
        m.clear();
        assert_eq!((m.label().as_str(), m.position()), ("", (0, 0)));
    }
}
