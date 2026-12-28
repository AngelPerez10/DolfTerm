//! The search of the scrollback: literal text, any case, over the history and the screen.
//!
//! The whole history may be 100,000 lines of 1,000 columns, and the reader thread waits while
//! the terminal is locked, so a [`SearchScan`] goes through it in bounded pieces
//! ([`Terminal::search_step`]), from the newest line to the oldest, and its caller unlocks the
//! terminal between two of them. The pattern and the matches kept are bounded too.
//!
//! A match is placed by lines counted from the oldest line held ([`MatchPoint`]): new output
//! does not move it while the history still grows. Once the history is full every new line drops
//! the oldest one and the places slip by as many lines, until the next scan.
//!
//! Security rule S27: the pattern is the user's text, so its `Debug` output shows only its length.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Line;
use alacritty_terminal::term::cell::Flags;

use crate::history::Scroll;
use crate::terminal::Terminal;

/// Longest pattern searched, in characters.
pub const MAX_LITERAL_CHARS: usize = 256;
/// Most matches a scan keeps (the newest ones); it stops there.
pub const MAX_SEARCH_MATCHES: usize = 10_000;
/// Cells one [`Terminal::search_step`] goes through; it adds the lines a wrapped line begins
/// with, at most as many again.
const STEP_CELLS: usize = 65_536;

/// A cell: `line` 0 is the oldest line of the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MatchPoint {
    pub line: u32,
    pub col: u16,
}

/// The cells of a match, both ends included (the second cell of a wide character too).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextMatch {
    pub start: MatchPoint,
    pub end: MatchPoint,
}

/// `c` without its case, one character for one: a letter whose lowercase takes several stays.
fn fold(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// Literal text to search for, in any case.
#[derive(Clone, PartialEq, Eq)]
pub struct LiteralPattern {
    chars: Vec<char>,
    /// Knuth-Morris-Pratt: the length of the longest prefix that is also a suffix of the first
    /// `i + 1` characters. The search is linear whatever the pattern and the text.
    prefixes: Vec<usize>,
}

impl std::fmt::Debug for LiteralPattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiteralPattern")
            .field("chars", &self.chars.len())
            .finish_non_exhaustive()
    }
}

impl LiteralPattern {
    /// `None` for an empty text or one longer than [`MAX_LITERAL_CHARS`].
    #[must_use]
    pub fn new(text: &str) -> Option<LiteralPattern> {
        let chars: Vec<char> = text.chars().take(MAX_LITERAL_CHARS + 1).map(fold).collect();
        if chars.is_empty() || chars.len() > MAX_LITERAL_CHARS {
            return None;
        }
        let mut prefixes = vec![0; chars.len()];
        let mut k = 0;
        for i in 1..chars.len() {
            while k > 0 && chars[i] != chars[k] {
                k = prefixes[k - 1];
            }
            if chars[i] == chars[k] {
                k += 1;
            }
            prefixes[i] = k;
        }
        Some(LiteralPattern { chars, prefixes })
    }

    /// Lines a match may reach past the one it starts in, in a grid `cols` wide (a wide
    /// character takes two cells).
    fn reach(&self, cols: usize) -> usize {
        (2 * self.chars.len()).div_ceil(cols.max(1)) + 1
    }
}

/// A pattern running over cells: how much of it matches so far, and where its characters are.
struct Matcher<'a> {
    pattern: &'a LiteralPattern,
    matched: usize,
    /// The places of the last characters, one per character of the pattern, as a ring.
    places: Vec<MatchPoint>,
    seen: usize,
}

impl Matcher<'_> {
    fn new(pattern: &LiteralPattern) -> Matcher<'_> {
        let origin = MatchPoint { line: 0, col: 0 };
        Matcher {
            pattern,
            matched: 0,
            places: vec![origin; pattern.chars.len()],
            seen: 0,
        }
    }

    /// The text ended: what follows continues no match.
    fn cut(&mut self) {
        self.matched = 0;
    }

    /// The next character, at `at`; the start of the match it completes, if it does. Matches
    /// do not overlap.
    fn push(&mut self, c: char, at: MatchPoint) -> Option<MatchPoint> {
        let chars = &self.pattern.chars;
        let c = fold(c);
        while self.matched > 0 && chars[self.matched] != c {
            self.matched = self.pattern.prefixes[self.matched - 1];
        }
        let slot = self.seen % chars.len();
        self.places[slot] = at;
        self.seen += 1;
        if chars[self.matched] != c {
            return None;
        }
        self.matched += 1;
        if self.matched < chars.len() {
            return None;
        }
        self.matched = 0;
        // The ring holds exactly the pattern's length: the oldest place is the next slot.
        Some(self.places[self.seen % chars.len()])
    }
}

/// A search of the history in progress. Its matches go from the newest to the oldest.
#[derive(Debug, Clone)]
pub struct SearchScan {
    pattern: LiteralPattern,
    /// Every line from this one down (counted as in [`MatchPoint`]) was searched; `None`
    /// before the first step.
    searched_from: Option<usize>,
    matches: Vec<TextMatch>,
    done: bool,
    truncated: bool,
}

impl SearchScan {
    #[must_use]
    pub fn new(pattern: LiteralPattern) -> SearchScan {
        SearchScan {
            pattern,
            searched_from: None,
            matches: Vec::new(),
            done: false,
            truncated: false,
        }
    }

    /// Whether the scan reached the oldest line, or its limit of matches.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Whether the scan stopped at [`MAX_SEARCH_MATCHES`]: there may be more.
    #[must_use]
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// The matches found so far, from the newest to the oldest.
    #[must_use]
    pub fn matches(&self) -> &[TextMatch] {
        &self.matches
    }

    #[must_use]
    pub fn into_matches(self) -> Vec<TextMatch> {
        self.matches
    }
}

fn to_u32(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

impl Terminal {
    /// The grid line of the line `line` counted from the oldest.
    fn engine_line(&self, line: usize) -> Line {
        let above = i64::try_from(line).unwrap_or(i64::MAX)
            - i64::try_from(self.scrollback_len()).unwrap_or(i64::MAX);
        Line(i32::try_from(above).unwrap_or(0))
    }

    /// Whether the text of the line `line` (from the oldest) goes on in the next one.
    fn wraps(&self, line: usize) -> bool {
        self.engine().grid()[self.engine_line(line)]
            .last()
            .is_some_and(|cell| cell.flags.contains(Flags::WRAPLINE))
    }

    /// Where the wrapped line that holds the start of the line `line` begins, looking at most
    /// down to `limit`.
    fn unwrapped_start(&self, line: usize, limit: usize) -> usize {
        let mut from = line;
        while from > limit && self.wraps(from - 1) {
            from -= 1;
        }
        from
    }

    /// Every match that starts in the lines `from..to` (from the oldest), in order; the text is
    /// read on past `to` while a wrapped line goes on, as far as a match reaches.
    fn matches_in(&self, pattern: &LiteralPattern, from: usize, to: usize) -> Vec<TextMatch> {
        let grid = self.engine().grid();
        let last = (to + pattern.reach(grid.columns())).min(grid.total_lines());
        let mut matcher = Matcher::new(pattern);
        let mut found = Vec::new();
        for line in from..last {
            if line >= to && !self.wraps(line - 1) {
                break;
            }
            for (col, cell) in (0_u16..).zip(&grid[self.engine_line(line)]) {
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let at = MatchPoint {
                    line: to_u32(line),
                    col,
                };
                // As it is shown: the engine marks the cells a tab skips with a tab.
                let shown = if cell.c == '\t' { ' ' } else { cell.c };
                let marks = cell.zerowidth().unwrap_or_default();
                for c in std::iter::once(shown).chain(marks.iter().copied()) {
                    let Some(start) = matcher.push(c, at) else {
                        continue;
                    };
                    if start.line >= to_u32(to) {
                        return found;
                    }
                    let wide = u16::from(cell.flags.contains(Flags::WIDE_CHAR));
                    found.push(TextMatch {
                        start,
                        end: MatchPoint {
                            col: col + wide,
                            ..at
                        },
                    });
                }
            }
            if !self.wraps(line) {
                matcher.cut();
            }
        }
        found
    }

    /// Goes through the next piece of `scan`, about 65,536 cells: it starts where a wrapped
    /// line does, unless that line alone is longer than the piece. Nothing once it is done.
    ///
    /// The terminal may have changed since the last step: the lines are counted from the oldest,
    /// so new output only adds lines the scan does not see.
    pub fn search_step(&self, scan: &mut SearchScan) {
        if scan.done {
            return;
        }
        let grid = self.engine().grid();
        let total = grid.total_lines();
        let to = scan.searched_from.map_or(total, |line| line.min(total));
        let lines = (STEP_CELLS / grid.columns().max(1)).max(1);
        let from = self.unwrapped_start(to.saturating_sub(lines), to.saturating_sub(2 * lines));
        let found = self.matches_in(&scan.pattern, from, to);
        let room = MAX_SEARCH_MATCHES - scan.matches.len();
        scan.matches.extend(found.iter().rev().take(room));
        scan.truncated = found.len() > room;
        scan.searched_from = Some(from);
        scan.done = from == 0 || scan.truncated;
    }

    /// The line of the first visible row, counted from the oldest line (as in [`MatchPoint`]).
    #[must_use]
    pub fn first_visible_line(&self) -> u32 {
        to_u32(self.scrollback_len() - self.display_offset())
    }

    /// The matches of `pattern` with a cell on the visible screen, from top to bottom. Bounded by
    /// the screen, so it may run for every frame.
    #[must_use]
    pub fn visible_matches(&self, pattern: &LiteralPattern) -> Vec<TextMatch> {
        let grid = self.engine().grid();
        let (rows, top) = (
            grid.screen_lines(),
            grid.history_size() - grid.display_offset(),
        );
        // From where the wrapped line at the top begins, as the scan does, within a screen.
        let above = rows.max(pattern.reach(grid.columns()));
        let from = self.unwrapped_start(top, top.saturating_sub(above));
        let mut found = self.matches_in(pattern, from, top + rows);
        found.retain(|m| m.end.line >= to_u32(top));
        found
    }

    /// Scrolls the view so that `m` is on the screen, below its first `covered` rows: not at all
    /// if it already is, else to the middle, or lower if that is covered. `true` if the view
    /// moved.
    pub fn show_match(&mut self, m: TextMatch, covered: u16) -> bool {
        let rows = self.engine().grid().screen_lines();
        let (history, offset) = (self.scrollback_len(), self.display_offset());
        let top = history - offset;
        let (start, end) = (m.start.line as usize, m.end.line as usize);
        if start >= top + usize::from(covered) && end < top + rows {
            return false;
        }
        let row = (rows / 2).max(usize::from(covered)).min(rows - 1);
        let new_top = start.saturating_sub(row).min(history);
        let up = i64::try_from(top).unwrap_or(0) - i64::try_from(new_top).unwrap_or(0);
        self.scroll(Scroll::Lines(i32::try_from(up).unwrap_or(0)));
        self.display_offset() != offset
    }
}
