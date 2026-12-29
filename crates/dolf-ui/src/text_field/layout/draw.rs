//! Drawing of a [`FieldLayout`]: the selection, the text or the placeholder, the IME's
//! provisional text and the caret.

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};

use super::FieldLayout;
use crate::chrome::theme::{FIELD_SELECTION, TEXT, TEXT_SECONDARY};
use crate::text_field::TextField;

/// Extra width a line's text rectangle gets, so the canvas never trims it: a piece of a line
/// may measure slightly more than the difference between its stops.
const SLACK: f32 = 8.0;
/// Width a selected line break shows, in DIPs.
const BREAK_W: f32 = 4.0;

/// How a field is drawn besides its layout.
#[derive(Debug, Clone, Copy)]
pub struct FieldPaint<'a> {
    /// Shown while the field is empty.
    pub placeholder: &'a str,
    pub text: Color,
    /// The field gets the keys: it shows its caret and its selection.
    pub focused: bool,
}

/// A field to draw: what its owner keeps of it between frames.
#[derive(Debug, Clone, Copy)]
pub struct FieldView<'a> {
    pub field: &'a TextField,
    /// Its layout in the last frame, if it was drawn.
    pub last: Option<&'a FieldLayout>,
    /// The field gets the keys and the window has the focus.
    pub focused: bool,
}

impl FieldView<'_> {
    /// Lays the field out in `rect` and draws it; the owner keeps the layout for the pointer,
    /// the keys that move between lines and the next frame.
    pub(crate) fn draw(
        &self,
        c: &mut dyn Canvas,
        rect: RectF,
        style: TextStyle,
        placeholder: &str,
    ) -> FieldLayout {
        let layout = FieldLayout::compute(c, self.field, rect, style, self.last);
        layout.draw(
            c,
            &FieldPaint {
                placeholder,
                text: TEXT,
                focused: self.focused,
            },
        );
        layout
    }
}

impl FieldLayout {
    /// Draws the field: its selection, its text (or the placeholder), the IME's provisional
    /// text underlined, and the caret, which does not blink (nothing runs at rest).
    pub fn draw(&self, c: &mut dyn Canvas, paint: &FieldPaint<'_>) {
        if self.shown.is_empty() && !paint.placeholder.is_empty() {
            let r = RectF {
                y: self.row_y(0),
                h: Self::line_height(self.style),
                ..self.rect
            };
            c.text(
                r,
                paint.placeholder,
                self.style,
                TEXT_SECONDARY,
                Align::Start,
            );
        }
        let rows = if self.multiline {
            self.first..self.lines.len().min(self.first + self.rows_shown())
        } else {
            0..self.lines.len().min(1)
        };
        for row in rows {
            self.draw_line(c, row, paint);
        }
        if paint.focused {
            let caret = self.caret_rect();
            c.fill_rect(
                RectF {
                    y: caret.y + 1.0,
                    h: caret.h - 2.0,
                    ..caret
                },
                paint.text,
            );
        }
    }

    fn draw_line(&self, c: &mut dyn Canvas, row: usize, paint: &FieldPaint<'_>) {
        let Some(line) = self.lines.get(row) else {
            return;
        };
        let (y, scroll) = (self.row_y(row), self.scroll_x(line));
        let from = if self.multiline {
            line.range.start
        } else {
            self.first
        };
        // What fits: whole characters only.
        let to = line
            .stops
            .iter()
            .take_while(|s| s.1 - scroll <= self.rect.w)
            .last()
            .map_or(from, |s| s.0);
        let x = |at: usize| self.rect.x + line.x(at.clamp(from, to)) - scroll;
        if let Some(sel) = self.selection.as_ref().filter(|_| paint.focused)
            && sel.start <= line.range.end
            && sel.end > line.range.start
        {
            let left = x(sel.start);
            let mut right = x(sel.end);
            if sel.end > line.range.end && !line.wrapped {
                right = (right + BREAK_W).min(self.rect.x + self.rect.w);
            }
            if right > left {
                c.fill_rect(
                    RectF {
                        x: left,
                        y,
                        w: right - left,
                        h: Self::line_height(self.style),
                    },
                    FIELD_SELECTION,
                );
            }
        }
        let text = self.shown.get(from..to).unwrap_or_default().trim_end();
        if !text.is_empty() {
            c.text(
                RectF {
                    x: self.rect.x,
                    y,
                    w: (x(to) - self.rect.x).ceil() + SLACK,
                    h: Self::line_height(self.style),
                },
                text,
                self.style,
                paint.text,
                Align::Start,
            );
        }
        if let Some(comp) = &self.composing
            && comp.start < line.range.end
            && comp.end > line.range.start
        {
            let under = y + Self::line_height(self.style) - 1.5;
            c.line(
                (x(comp.start), under),
                (x(comp.end), under),
                1.0,
                paint.text,
            );
        }
    }
}
