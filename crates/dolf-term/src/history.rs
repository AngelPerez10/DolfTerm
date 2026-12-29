//! Scrollback, search and selection types.

/// Viewport scrolling request; `Lines(n > 0)` moves up into the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scroll {
    Lines(i32),
    PageUp,
    PageDown,
    Top,
    Bottom,
}

/// Cell position; `line` 0 is the first visible row when not scrolled, negative lines are history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct GridPoint {
    pub line: i32,
    pub col: u16,
}

/// Inclusive range of cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextRange {
    pub start: GridPoint,
    pub end: GridPoint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchDirection {
    Forward,
    Backward,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionKind {
    Simple,
    Block,
    Line,
    /// Expands to the word under the pointer (engine default separators).
    Word,
}

/// Which half of a cell a pointer position falls in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SearchError {
    #[error("search pattern is too long")]
    PatternTooLong,
    #[error("invalid search pattern: {0}")]
    InvalidPattern(String),
}

/// Longest accepted search pattern, in bytes.
pub const MAX_SEARCH_PATTERN_BYTES: usize = 1_024;

// ---- Engine glue: the only place where alacritty types meet `GridPoint`. ----

use crate::listener::EventProxy;
use alacritty_terminal::grid::{Dimensions, Scroll as EngineScroll};
use alacritty_terminal::index::{Column, Direction, Line, Point, Side as EngineSide};
use alacritty_terminal::selection::{Selection, SelectionRange, SelectionType};
use alacritty_terminal::term::Term;
use alacritty_terminal::term::search::RegexSearch;

type Engine = Term<EventProxy>;

/// The initial `ConPTY` clear can push one row into history. Alacritty allocates
/// 1,000 rows for it. Release just the spare rows, once, while the first prompt
/// is still above the bottom. Keep the cache when output is already scrolling.
pub(crate) fn trim_startup_cache(term: &mut Engine, pending: &mut bool) {
    if !*pending || term.grid().history_size() == 0 {
        return;
    }
    *pending = false;
    let grid = term.grid_mut();
    if grid.history_size() == 1 && grid.cursor.point.line < grid.bottommost_line() {
        grid.truncate();
    }
}

/// `Lines(n)` is clamped to the scrollable extent: the engine adds it to the offset unchecked.
pub(crate) fn to_engine_scroll(term: &Engine, s: Scroll) -> EngineScroll {
    match s {
        Scroll::Lines(n) => {
            let grid = term.grid();
            let bound =
                i32::try_from(grid.history_size() + grid.screen_lines()).unwrap_or(i32::MAX);
            EngineScroll::Delta(n.clamp(-bound, bound))
        }
        Scroll::PageUp => EngineScroll::PageUp,
        Scroll::PageDown => EngineScroll::PageDown,
        Scroll::Top => EngineScroll::Top,
        Scroll::Bottom => EngineScroll::Bottom,
    }
}

/// Convert to an engine point, clamped into the grid (history included).
fn to_point(term: &Engine, p: GridPoint) -> Point {
    let grid = term.grid();
    let top = -i64::try_from(grid.history_size()).unwrap_or(i64::MAX);
    let bottom = i64::try_from(grid.screen_lines()).unwrap_or(i64::MAX) - 1;
    let line = i64::from(p.line).clamp(top, bottom);
    Point::new(
        Line(i32::try_from(line).unwrap_or(0)),
        Column(usize::from(p.col).min(grid.columns().saturating_sub(1))),
    )
}

fn from_point(p: Point) -> GridPoint {
    GridPoint {
        line: p.line.0,
        col: u16::try_from(p.column.0).unwrap_or(u16::MAX),
    }
}

fn ordered(term: &Engine, r: TextRange) -> (Point, Point) {
    let (a, b) = (to_point(term, r.start), to_point(term, r.end));
    if a <= b { (a, b) } else { (b, a) }
}

pub(crate) fn search(
    term: &Engine,
    pattern: &str,
    origin: GridPoint,
    dir: SearchDirection,
) -> Result<Option<TextRange>, SearchError> {
    if pattern.len() > MAX_SEARCH_PATTERN_BYTES {
        return Err(SearchError::PatternTooLong);
    }
    // The engine error echoes engine internals; keep the message fixed and pattern-free.
    let mut regex = RegexSearch::new(pattern).map_err(|_| {
        SearchError::InvalidPattern("malformed or unsupported regular expression".into())
    })?;
    let (direction, side) = match dir {
        SearchDirection::Forward => (Direction::Right, EngineSide::Left),
        SearchDirection::Backward => (Direction::Left, EngineSide::Right),
    };
    Ok(term
        .search_next(&mut regex, to_point(term, origin), direction, side, None)
        .map(|m| TextRange {
            start: from_point(*m.start()),
            end: from_point(*m.end()),
        }))
}

pub(crate) fn text_in_range(term: &Engine, r: TextRange) -> String {
    let (start, end) = ordered(term, r);
    term.bounds_to_string(start, end)
}

fn to_engine_side(side: Side) -> EngineSide {
    match side {
        Side::Left => EngineSide::Left,
        Side::Right => EngineSide::Right,
    }
}

fn to_selection_type(kind: SelectionKind) -> SelectionType {
    match kind {
        SelectionKind::Simple => SelectionType::Simple,
        SelectionKind::Block => SelectionType::Block,
        SelectionKind::Line => SelectionType::Lines,
        SelectionKind::Word => SelectionType::Semantic,
    }
}

/// Visible cell `(row, col)` as a grid point, clamped to the screen and shifted by `display_offset`.
pub(crate) fn viewport_point(term: &Engine, row: u16, col: u16) -> GridPoint {
    let grid = term.grid();
    let row = usize::from(row).min(grid.screen_lines().saturating_sub(1));
    let col = usize::from(col).min(grid.columns().saturating_sub(1));
    let line = i32::try_from(row).unwrap_or(i32::MAX)
        - i32::try_from(grid.display_offset()).unwrap_or(i32::MAX);
    GridPoint {
        line,
        col: u16::try_from(col).unwrap_or(u16::MAX),
    }
}

pub(crate) fn new_selection(
    term: &Engine,
    at: GridPoint,
    side: Side,
    kind: SelectionKind,
) -> Selection {
    Selection::new(
        to_selection_type(kind),
        to_point(term, at),
        to_engine_side(side),
    )
}

pub(crate) fn update_selection(term: &mut Engine, to: GridPoint, side: Side) {
    let point = to_point(term, to);
    if let Some(sel) = term.selection.as_mut() {
        sel.update(point, to_engine_side(side));
    }
}

/// Brings the view back to the history. The engine moves it up with every line that leaves a
/// region of the screen, also when the line goes nowhere, and may leave it above the oldest one.
pub(crate) fn keep_view_inside(term: &mut Engine) {
    let grid = term.grid();
    let above = grid.display_offset().saturating_sub(grid.history_size());
    if above > 0 {
        let down = i32::try_from(above).unwrap_or(i32::MAX);
        term.scroll_display(EngineScroll::Delta(-down));
    }
}

/// The cells of the selection; `None` if there are none. A block between the two halves of the
/// last column begins past it for the engine, which panics when asked for its text.
pub(crate) fn selected(term: &Engine) -> Option<SelectionRange> {
    let range = term.selection.as_ref()?.to_range(term)?;
    (range.start.column < term.columns()).then_some(range)
}

/// True when the selection covers at least one cell.
pub(crate) fn has_selection(term: &Engine) -> bool {
    selected(term).is_some()
}

pub(crate) fn selection(term: &Engine, r: TextRange, kind: SelectionKind) -> Selection {
    let (start, end) = ordered(term, r);
    let mut sel = Selection::new(to_selection_type(kind), start, EngineSide::Left);
    sel.update(end, EngineSide::Right);
    sel
}

pub(crate) fn selection_text(term: &Engine) -> Option<String> {
    selected(term)?;
    let mut text = term.selection_to_string()?;
    if matches!(
        term.selection,
        Some(Selection {
            ty: SelectionType::Lines,
            ..
        })
    ) && text.ends_with('\n')
    {
        text.pop();
    }
    Some(text)
}
