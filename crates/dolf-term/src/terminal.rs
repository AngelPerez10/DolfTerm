//! `Terminal`: the engine-agnostic facade over `alacritty_terminal`.
use crate::history::{
    self, GridPoint, Scroll, SearchDirection, SearchError, SelectionKind, Side, TextRange,
};
use crate::input::InputModes;
use crate::listener::{COLOR_REPLY_RESERVE, EventProxy, Outbox, lock};
use crate::mouse::{MouseEncoding, MouseModes, MouseTracking};
use crate::numbering::Numbering;
use crate::osc_guard::{OscGuard, ProgressReport, ShellReport};
use crate::palette;
use crate::win32_input::ModeScanner;
use alacritty_terminal::event::WindowSize;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::COUNT as COLOR_COUNT;
use alacritty_terminal::term::{Config, Osc52, Term, TermMode};
use alacritty_terminal::vte::ansi::{Processor, Rgb};
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Upper bound, in bytes, of everything written to the PTY-response queue during one `advance`.
pub const MAX_RESPONSE_BYTES_PER_ADVANCE: usize = 4_096;

/// Most scrollback lines a terminal keeps; larger `scrollback_lines` requests are clamped.
pub const MAX_SCROLLBACK_LINES: u32 = 100_000;

/// Largest number of columns a terminal accepts; larger requests are clamped.
pub const MAX_COLS: u16 = 1000;
/// Fewest columns of a terminal: a wide character takes two, and the engine never ends laying
/// one out again in a single column (it takes all the memory).
pub const MIN_TERM_COLS: u16 = 2;
/// Largest number of rows a terminal accepts; larger requests are clamped.
pub const MAX_ROWS: u16 = 500;

/// Terminal geometry in cells plus the cell size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width_px: u16,
    pub cell_height_px: u16,
}

impl GridSize {
    /// Geometry with the default 10x20 px cell.
    #[must_use]
    pub fn new(cols: u16, rows: u16) -> GridSize {
        GridSize {
            cols,
            rows,
            cell_width_px: 10,
            cell_height_px: 20,
        }
    }
}

/// OSC 52 policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ClipboardPolicy {
    /// OSC 52 is ignored.
    Disabled,
    /// Applications may write to the clipboard, never read it.
    #[default]
    CopyOnly,
}

/// Engine configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalConfig {
    /// Scrollback lines to keep; clamped to [`MAX_SCROLLBACK_LINES`].
    pub scrollback_lines: u32,
    pub clipboard: ClipboardPolicy,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        TerminalConfig {
            scrollback_lines: 10_000,
            clipboard: ClipboardPolicy::CopyOnly,
        }
    }
}

/// Notifications for the host, collapsed per [`Terminal::take_events`] batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalEvent {
    /// The final (sanitized) title of the batch.
    TitleChanged(String),
    /// The final title state of the batch is "no title".
    TitleReset,
    /// One or more BELs arrived.
    Bell,
    /// The latest OSC 52 copy of the batch (only with [`ClipboardPolicy::CopyOnly`]).
    ClipboardStore(String),
    /// The valid OSC 9;4 progress of the batch: the latest, and whether any reported work.
    Progress(ProgressReport),
    /// What the shell reported in the batch: its latest folder, and whether it is back.
    Shell(ShellReport),
}

/// Cursor position, zero-based, relative to the visible screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorPos {
    pub row: u16,
    pub col: u16,
}

/// Private `Dimensions` implementation (the engine helper is test-gated).
struct Dims {
    cols: usize,
    rows: usize,
}

impl Dimensions for Dims {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// Cols in `MIN_TERM_COLS..=MAX_COLS` and rows in `1..=MAX_ROWS`.
fn clamp(size: GridSize) -> GridSize {
    GridSize {
        cols: size.cols.clamp(MIN_TERM_COLS, MAX_COLS),
        rows: size.rows.clamp(1, MAX_ROWS),
        ..size
    }
}

fn dims(size: GridSize) -> Dims {
    Dims {
        cols: usize::from(size.cols.max(MIN_TERM_COLS)),
        rows: usize::from(size.rows.max(1)),
    }
}

fn window_size(size: GridSize) -> WindowSize {
    WindowSize {
        num_lines: size.rows,
        num_cols: size.cols,
        cell_width: size.cell_width_px,
        cell_height: size.cell_height_px,
    }
}

/// A VT terminal: feed it bytes, read back text, events and PTY responses.
pub struct Terminal {
    term: Term<EventProxy>,
    processor: Processor,
    guard: OscGuard,
    scanner: ModeScanner,
    outbox: Arc<Mutex<Outbox>>,
    size: GridSize,
    title: Option<String>,
    numbering: Numbering,
    trim_startup_cache: bool,
}

impl fmt::Debug for Terminal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Terminal")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl Terminal {
    /// Creates a terminal; `size` is clamped to `MIN_TERM_COLS..=MAX_COLS` x `1..=MAX_ROWS` (see
    /// [`Terminal::size`]) and `config.scrollback_lines` to [`MAX_SCROLLBACK_LINES`].
    #[must_use]
    pub fn new(size: GridSize, config: &TerminalConfig) -> Terminal {
        let size = clamp(size);
        let (proxy, outbox) = EventProxy::new(window_size(size), config.clipboard);
        let history = config.scrollback_lines.min(MAX_SCROLLBACK_LINES) as usize;
        let engine_config = Config {
            scrolling_history: history,
            osc52: match config.clipboard {
                ClipboardPolicy::Disabled => Osc52::Disabled,
                ClipboardPolicy::CopyOnly => Osc52::OnlyCopy,
            },
            ..Config::default()
        };
        Terminal {
            term: Term::new(engine_config, &dims(size), proxy),
            processor: Processor::new(),
            guard: OscGuard::new(),
            scanner: ModeScanner::new(),
            outbox,
            size,
            title: None,
            numbering: Numbering::new(history),
            trim_startup_cache: history > 0,
        }
    }

    /// Feed bytes received from the PTY.
    pub fn advance(&mut self, bytes: &[u8]) {
        lock(&self.outbox).begin_advance();
        let Terminal {
            processor,
            term,
            guard,
            scanner,
            numbering,
            ..
        } = self;
        scanner.scan(bytes);
        guard.filter(bytes, &mut |chunk| numbering.feed(processor, term, chunk));
        history::trim_startup_cache(term, &mut self.trim_startup_cache);
        history::keep_view_inside(term);
        if let Some(progress) = guard.take_progress() {
            ProgressReport::merge_into(&mut lock(&self.outbox).progress, progress);
        }
        if let Some(shell) = guard.take_shell() {
            ShellReport::merge_into(&mut lock(&self.outbox).shell, shell);
        }
        self.absorb();
    }

    /// Whether the session switched `ConPTY`'s win32-input-mode (DECSET 9001) on.
    #[must_use]
    pub fn win32_input_mode(&self) -> bool {
        self.scanner.enabled()
    }

    /// Change the geometry (clamped like in [`Terminal::new`]); content is reflowed by the engine.
    pub fn resize(&mut self, size: GridSize) {
        let size = clamp(size);
        self.term.resize(dims(size));
        self.numbering.resized(&self.term);
        self.size = size;
        lock(&self.outbox).window = window_size(size);
    }

    /// Engine access for the sibling `render` module.
    pub(crate) fn engine(&self) -> &Term<EventProxy> {
        &self.term
    }

    /// The numbers of the lines, for the sibling `search` module.
    pub(crate) fn numbering(&self) -> &Numbering {
        &self.numbering
    }

    #[must_use]
    pub fn size(&self) -> GridSize {
        self.size
    }

    /// Visible rows joined by `\n`: trailing blanks trimmed per row, trailing empty rows dropped,
    /// wide-character spacer cells omitted.
    #[must_use]
    pub fn screen_text(&self) -> String {
        let grid = self.term.grid();
        let mut rows: Vec<String> = Vec::with_capacity(grid.screen_lines());
        let offset = grid.display_offset();
        for line in 0..grid.screen_lines() {
            let mut text = String::new();
            let row = i32::try_from(line)
                .unwrap_or(i32::MAX)
                .saturating_sub(i32::try_from(offset).unwrap_or(i32::MAX));
            for col in 0..grid.columns() {
                let cell = &grid[Line(row)][Column(col)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                // The engine marks cells skipped by HT with '	' (to round-trip tabs on copy);
                // visually they are blank, as in xterm.
                text.push(if cell.c == '\t' { ' ' } else { cell.c });
                if let Some(extra) = cell.zerowidth() {
                    text.extend(extra);
                }
            }
            text.truncate(text.trim_end_matches(' ').len());
            rows.push(text);
        }
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        rows.join("\n")
    }

    /// Lines currently held in the scrollback history.
    #[must_use]
    pub fn scrollback_len(&self) -> usize {
        self.term.grid().history_size()
    }

    /// How many lines the view is scrolled up into the history (0 = live screen).
    #[must_use]
    pub fn display_offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    /// Scroll the viewport; offsets are clamped to the available history.
    pub fn scroll(&mut self, s: Scroll) {
        self.term
            .scroll_display(history::to_engine_scroll(&self.term, s));
    }

    /// Regex search (case-insensitive unless the pattern has an uppercase letter) over the whole
    /// history and screen, starting at `origin` (clamped into the grid) and wrapping around.
    ///
    /// # Errors
    /// `PatternTooLong` above [`MAX_SEARCH_PATTERN_BYTES`]; `InvalidPattern` when the pattern does
    /// not compile (the message never contains the pattern).
    ///
    /// `Ok(None)` normally means no match, but it can also mean the regex hit the engine's
    /// complexity limit, so it is not proof of absence. The scan is synchronous over the whole
    /// history: call it off the UI thread.
    pub fn search(
        &mut self,
        pattern: &str,
        origin: GridPoint,
        dir: SearchDirection,
    ) -> Result<Option<TextRange>, SearchError> {
        history::search(&self.term, pattern, origin, dir)
    }

    /// Text of an inclusive range (endpoints clamped, swapped if reversed). Cells skipped by a
    /// horizontal tab copy as one tab character (U+0009), exactly as the engine does; `screen_text` instead
    /// renders them as spaces.
    #[must_use]
    pub fn text_in_range(&self, r: TextRange) -> String {
        history::text_in_range(&self.term, r)
    }

    /// Set (or clear with `None`) the selection. The range is inclusive and clamped to the grid.
    ///
    /// The engine moves the selection with the content as it scrolls into history, and clears it
    /// on column resize and on clear.
    pub fn set_selection(&mut self, r: Option<TextRange>, kind: SelectionKind) {
        self.term.selection = r.map(|r| history::selection(&self.term, r, kind));
    }

    /// Visible cell `(row, col)` as a grid point, accounting for the scrollback offset
    /// (`line = row - display_offset`); both coordinates are clamped to the screen.
    #[must_use]
    pub fn viewport_point(&self, row: u16, col: u16) -> GridPoint {
        history::viewport_point(&self.term, row, col)
    }

    /// Start a new selection at `at` (clamped to the grid), replacing any previous one.
    pub fn start_selection(&mut self, at: GridPoint, side: Side, kind: SelectionKind) {
        self.term.selection = Some(history::new_selection(&self.term, at, side, kind));
    }

    /// Extend the selection to `to`; does nothing without a selection.
    pub fn update_selection(&mut self, to: GridPoint, side: Side) {
        history::update_selection(&mut self.term, to, side);
    }

    /// Remove the selection.
    pub fn clear_selection(&mut self) {
        self.term.selection = None;
    }

    /// True only when the selection covers at least one cell.
    #[must_use]
    pub fn has_selection(&self) -> bool {
        history::has_selection(&self.term)
    }

    /// Selected text, if any. Tab-skipped cells copy as one tab character (U+0009), as the engine does; a `Line`
    /// selection carries no trailing newline.
    #[must_use]
    pub fn selection_text(&self) -> Option<String> {
        history::selection_text(&self.term)
    }

    #[must_use]
    pub fn cursor(&self) -> CursorPos {
        let p = self.term.grid().cursor.point;
        CursorPos {
            row: u16::try_from(p.line.0.max(0)).unwrap_or(u16::MAX),
            col: u16::try_from(p.column.0).unwrap_or(u16::MAX),
        }
    }

    /// Modes that change keyboard encoding, as currently set by the application.
    #[must_use]
    pub fn input_modes(&self) -> InputModes {
        let mode = self.term.mode();
        InputModes {
            app_cursor: mode.contains(TermMode::APP_CURSOR),
            app_keypad: mode.contains(TermMode::APP_KEYPAD),
            bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
            newline_mode: mode.contains(TermMode::LINE_FEED_NEW_LINE),
        }
    }

    /// Mouse and focus reporting modes as currently set by the application.
    #[must_use]
    pub fn mouse_modes(&self) -> MouseModes {
        let mode = self.term.mode();
        let tracking = if mode.contains(TermMode::MOUSE_MOTION) {
            MouseTracking::Motion
        } else if mode.contains(TermMode::MOUSE_DRAG) {
            MouseTracking::Drag
        } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
            MouseTracking::Click
        } else {
            MouseTracking::Off
        };
        let encoding = if mode.contains(TermMode::SGR_MOUSE) {
            MouseEncoding::Sgr
        } else if mode.contains(TermMode::UTF8_MOUSE) {
            MouseEncoding::Utf8
        } else {
            MouseEncoding::Default
        };
        MouseModes {
            tracking,
            encoding,
            alternate_scroll: mode.contains(TermMode::ALTERNATE_SCROLL),
            alt_screen: mode.contains(TermMode::ALT_SCREEN),
            focus_events: mode.contains(TermMode::FOCUS_IN_OUT),
        }
    }

    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Drain pending host notifications, collapsed since the previous call: at most one
    /// [`TerminalEvent::Bell`], only the final title state ([`TerminalEvent::TitleChanged`] or
    /// [`TerminalEvent::TitleReset`]), at most one [`TerminalEvent::ClipboardStore`] with the
    /// latest text and at most one [`TerminalEvent::Progress`] with the latest value (and
    /// whether any value of the batch reported work). Pending notifications take constant
    /// memory however many arrive.
    pub fn take_events(&mut self) -> Vec<TerminalEvent> {
        lock(&self.outbox).take_events()
    }

    /// Drain bytes the terminal wants written back to the PTY (DA, DSR, colour queries, ...).
    pub fn take_pty_responses(&mut self) -> Vec<u8> {
        std::mem::take(&mut lock(&self.outbox).responses)
    }

    /// When an open synchronized update (DEC 2026) must be force-closed, if one is open.
    #[must_use]
    pub fn sync_deadline(&self) -> Option<Instant> {
        self.processor.sync_timeout().sync_timeout()
    }

    /// Force-close the synchronized update if its deadline has passed.
    pub fn flush_expired_sync(&mut self, now: Instant) {
        if self.sync_deadline().is_some_and(|d| now >= d) {
            lock(&self.outbox).begin_advance();
            self.processor.stop_sync(&mut self.term);
            history::keep_view_inside(&mut self.term);
            self.numbering.settle(&self.term);
            self.absorb();
        }
    }

    /// Fold engine output into facade state: title tracking and colour-query answers.
    fn absorb(&mut self) {
        let mut out = lock(&self.outbox);
        // The pending title slot always holds the latest state, so re-applying it is harmless.
        match &out.title {
            Some(TerminalEvent::TitleChanged(t)) => self.title = Some(t.clone()),
            Some(TerminalEvent::TitleReset) => self.title = None,
            _ => {}
        }
        // Answers are spliced at the offset where the query arrived so replies keep the order of
        // the queries (apps use DA1 as a sentinel after OSC 10/11). The palette is read once the
        // chunk is fully processed, so a colour changed later in the same chunk is reported new.
        let mut shift = 0;
        for q in std::mem::take(&mut out.pending_colors) {
            let set = (q.index < COLOR_COUNT)
                .then(|| self.term.colors()[q.index])
                .flatten();
            let (r, g, b) =
                set.map_or_else(|| palette::default_color(q.index), |c| (c.r, c.g, c.b));
            let reply = (q.format)(Rgb { r, g, b });
            // The reserve was taken when the query arrived: refund what the reply does not use.
            // A reply that somehow exceeds it is dropped, never truncated.
            if reply.len() > COLOR_REPLY_RESERVE {
                continue;
            }
            out.budget += COLOR_REPLY_RESERVE - reply.len();
            let at = (q.offset + shift).min(out.responses.len());
            out.responses.splice(at..at, reply.bytes());
            shift += reply.len();
        }
    }
}
