//! Where a [`TextField`] draws its text: the lines (wrapped in a field of several), the scroll
//! that keeps the caret in sight, and the way back from a point to a position in the text.
//!
//! The canvas cannot clip, so only whole characters that fit are drawn: a field of one line
//! scrolls by characters.

mod draw;
mod lines;

use std::ops::Range;

use dolf_render::{Canvas, RectF, TextStyle};

use super::TextField;
use lines::{Line, break_lines, scroll_to};

pub use draw::{FieldPaint, FieldView};

/// Width of the caret, in DIPs.
const CARET_W: f32 = 1.0;

/// A [`TextField`] placed in a rectangle: what is drawn of it, and which position is under a
/// point.
#[derive(Clone, PartialEq)]
pub struct FieldLayout {
    rect: RectF,
    style: TextStyle,
    multiline: bool,
    /// The text with the IME's provisional text at the caret.
    shown: String,
    lines: Vec<Line>,
    /// One line: the first drawn byte of the text. Several: the first drawn line.
    first: usize,
    /// The caret in `shown`.
    caret: usize,
    selection: Option<Range<usize>>,
    /// The IME's provisional text in `shown`.
    composing: Option<Range<usize>>,
}

/// Only lengths (S27, D45): never the text.
impl std::fmt::Debug for FieldLayout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FieldLayout")
            .field("rect", &self.rect)
            .field("len", &self.shown.len())
            .field("lines", &self.lines.len())
            .field("first", &self.first)
            .finish_non_exhaustive()
    }
}

impl FieldLayout {
    /// Baseline spacing for caret positioning, painting and pointer hit testing, in DIPs.
    pub(crate) fn line_height(style: TextStyle) -> f32 {
        match style {
            TextStyle::Kpi => 40.0,
            TextStyle::KpiSmall => 28.0,
            _ => 18.0,
        }
    }

    /// Centre the visible rows in the field, returning the first row for the leading icon.
    /// The placeholder may occupy more lines than the empty field itself.
    pub(crate) fn center_rows(&mut self, empty_rows: usize) -> RectF {
        let rows = if self.shown.is_empty() {
            empty_rows
        } else {
            self.lines.len()
        };
        let line_h = Self::line_height(self.style);
        #[allow(clippy::cast_precision_loss)] // Only the rows that fit in the view.
        let height = rows.min(self.rows_shown()) as f32 * line_h;
        self.rect.y += (self.rect.h - height) / 2.0;
        self.rect.h = height;
        RectF {
            h: line_h,
            ..self.rect
        }
    }

    /// Lays `field` out in `rect` (DIPs). `last` is its layout in the last frame: it keeps the
    /// scroll, and its lines when the text did not change.
    pub fn compute(
        c: &mut dyn Canvas,
        field: &TextField,
        rect: RectF,
        style: TextStyle,
        last: Option<&FieldLayout>,
    ) -> FieldLayout {
        let mut shown = field.text.clone();
        let mut caret = field.cursor;
        let mut composing = None;
        if let Some(comp) = &field.composition {
            shown.insert_str(field.cursor, &comp.text);
            composing = Some(field.cursor..field.cursor + comp.text.len());
            caret += comp
                .text
                .char_indices()
                .nth(comp.cursor)
                .map_or(comp.text.len(), |(i, _)| i);
        }
        let width = (rect.w - CARET_W).max(0.0);
        let multiline = field.multiline;
        let last = last.filter(|l| l.multiline == multiline && l.style == style);
        let lines = match last {
            Some(l) if l.shown == shown && l.rect.w.to_bits() == rect.w.to_bits() => {
                l.lines.clone()
            }
            _ => break_lines(c, &shown, style, multiline.then_some(width)),
        };
        let mut layout = FieldLayout {
            rect,
            style,
            multiline,
            shown,
            lines,
            first: last.map_or(0, |l| l.first),
            caret,
            selection: field.selection().filter(|_| field.composition.is_none()),
            composing,
        };
        layout.first = if multiline {
            let row = layout.row_of(caret);
            let rows = layout.rows_shown();
            layout
                .first
                .min(row)
                .max((row + 1).saturating_sub(rows))
                .min(layout.lines.len().saturating_sub(rows))
        } else {
            layout
                .lines
                .first()
                .map_or(0, |l| scroll_to(l, caret, layout.first, width))
        };
        layout
    }

    /// Whether the layout shows `field` as it is now (it may have changed since the last frame).
    pub(super) fn shows(&self, field: &TextField) -> bool {
        self.composing.is_none() && self.shown == field.text
    }

    /// The caret, in DIPs: where the IME's windows go.
    #[must_use]
    pub fn caret_rect(&self) -> RectF {
        let row = self.row_of(self.caret);
        let x = self
            .lines
            .get(row)
            .map_or(0.0, |l| l.x(self.caret) - self.scroll_x(l));
        RectF {
            x: self.rect.x + x.clamp(0.0, (self.rect.w - CARET_W).max(0.0)),
            y: self.row_y(row),
            w: CARET_W,
            h: Self::line_height(self.style),
        }
    }

    /// The position of the text nearest to the point `p` (DIPs).
    #[must_use]
    pub fn index_at(&self, p: (f32, f32)) -> usize {
        let row = if self.multiline {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            // Never negative, and a float cast saturates.
            let down = ((p.1 - self.rect.y) / Self::line_height(self.style)).max(0.0) as usize;
            self.first
                .saturating_add(down.min(self.rows_shown().saturating_sub(1)))
                .min(self.lines.len().saturating_sub(1))
        } else {
            0
        };
        self.lines.get(row).map_or(0, |l| {
            self.to_text(l.nearest(p.0 - self.rect.x + self.scroll_x(l)))
        })
    }

    /// The start of the drawn line that holds the position `at`.
    pub(super) fn line_start(&self, at: usize) -> usize {
        self.lines.get(self.row_of(at)).map_or(0, |l| l.range.start)
    }

    /// The last position of the drawn line that holds the position `at`.
    pub(super) fn line_end(&self, at: usize) -> usize {
        self.lines
            .get(self.row_of(at))
            .map_or(self.shown.len(), Line::end)
    }

    /// The distance of the position `at` from the left edge of its line.
    pub(super) fn x_of(&self, at: usize) -> f32 {
        self.lines.get(self.row_of(at)).map_or(0.0, |l| l.x(at))
    }

    /// The position nearest to `x` in the line above (`up`) or below the one that holds `at`;
    /// `None` past the first or last line.
    pub(super) fn index_on_next_line(&self, at: usize, up: bool, x: f32) -> Option<usize> {
        let row = self.row_of(at);
        let next = if up { row.checked_sub(1)? } else { row + 1 };
        self.lines.get(next).map(|l| l.nearest(x))
    }

    /// How many lines the rectangle holds (at least one).
    fn rows_shown(&self) -> usize {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        // At least 1, and a float cast saturates.
        let rows = (self.rect.h / Self::line_height(self.style)).max(1.0) as usize;
        rows
    }

    /// The line that holds the position `at` of the shown text.
    fn row_of(&self, at: usize) -> usize {
        self.lines
            .iter()
            .rposition(|l| l.range.start <= at)
            .unwrap_or(0)
    }

    /// The top of the line `row`, in DIPs: a field of one line centres it.
    fn row_y(&self, row: usize) -> f32 {
        if !self.multiline {
            return self.rect.y + (self.rect.h - Self::line_height(self.style)) / 2.0;
        }
        #[allow(clippy::cast_precision_loss)] // a few lines
        let down = row.saturating_sub(self.first) as f32;
        self.rect.y + down * Self::line_height(self.style)
    }

    /// How far the line is scrolled to the left.
    fn scroll_x(&self, line: &Line) -> f32 {
        if self.multiline {
            0.0
        } else {
            line.x(self.first)
        }
    }

    /// The position in the field's text of `at` in the shown text: inside the IME's provisional
    /// text, where it started.
    fn to_text(&self, at: usize) -> usize {
        match &self.composing {
            Some(comp) if at >= comp.end => at - (comp.end - comp.start),
            Some(comp) => at.min(comp.start),
            None => at,
        }
    }
}
