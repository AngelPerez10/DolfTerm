//! The canvas every block draws through: nothing goes outside the pane.

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use crate::views::usage::layout::visible;

/// All drawing stays inside `pane`. Non-interactive graphics can request a vertical slice.
///
/// Dropping what crosses the top or bottom edge is intended (scrolling). Anything else it drops
/// is a layout error, counted in `misplaced` so the tests catch it: an element with an area
/// that lies within the pane's height but sticks out at a side, or one with a NaN.
pub(super) struct Clip<'a> {
    pub(super) c: &'a mut dyn Canvas,
    pub(super) pane: RectF,
    pub(super) misplaced: usize,
}

impl Clip<'_> {
    /// Retain the original horizontal bounds so clipping cannot hide layout mistakes.
    pub(super) fn slice(&self, r: RectF) -> Option<RectF> {
        let y = r.y.max(self.pane.y);
        let end = (r.y + r.h).min(self.pane.y + self.pane.h);
        (r.h > 0.0 && r.w > 0.0 && r.y.is_finite() && y < end).then_some(RectF {
            y,
            h: end - y,
            ..r
        })
    }

    /// Never rescale a partially visible bar or round the cut edge.
    pub(super) fn plot(&mut self, r: RectF, radius: f32, color: Color) {
        if let Some(part) = self.slice(r) {
            if radius > 0.0 && visible(self.pane, r) {
                self.fill_round_rect(r, radius, color);
            } else {
                self.fill_rect(part, color);
            }
        }
    }

    fn point_inside(&self, p: (f32, f32)) -> bool {
        p.0 >= self.pane.x
            && p.1 >= self.pane.y
            && p.0 <= self.pane.x + self.pane.w
            && p.1 <= self.pane.y + self.pane.h
    }

    fn in_band(&self, y: f32) -> bool {
        y >= self.pane.y && y <= self.pane.y + self.pane.h
    }

    /// Whether `r` may be drawn; a drop not caused by the scroll is counted as misplaced.
    fn admit(&mut self, r: RectF) -> bool {
        if visible(self.pane, r) {
            return true;
        }
        let nan = [r.x, r.y, r.w, r.h].iter().any(|v| v.is_nan());
        let sideways = r.w > 0.0 && r.h > 0.0 && self.in_band(r.y) && self.in_band(r.y + r.h);
        if nan || sideways {
            self.misplaced += 1;
        }
        false
    }

    /// As [`Clip::admit`], for a line.
    fn admit_line(&mut self, from: (f32, f32), to: (f32, f32)) -> bool {
        if self.point_inside(from) && self.point_inside(to) {
            return true;
        }
        let nan = [from.0, from.1, to.0, to.1].iter().any(|v| v.is_nan());
        if nan || (self.in_band(from.1) && self.in_band(to.1)) {
            self.misplaced += 1;
        }
        false
    }
}

impl Canvas for Clip<'_> {
    fn fill_rect(&mut self, r: RectF, c: Color) {
        if self.admit(r) {
            self.c.fill_rect(r, c);
        }
    }

    fn fill_round_rect(&mut self, r: RectF, radius: f32, c: Color) {
        if self.admit(r) {
            self.c.fill_round_rect(r, radius, c);
        }
    }

    fn stroke_round_rect(&mut self, r: RectF, radius: f32, width: f32, c: Color) {
        if self.admit(r) {
            self.c.stroke_round_rect(r, radius, width, c);
        }
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, c: Color) {
        if self.admit_line(from, to) {
            self.c.line(from, to, width, c);
        }
    }

    fn text(&mut self, r: RectF, s: &str, style: TextStyle, c: Color, align: Align) -> f32 {
        if self.admit(r) {
            self.c.text(r, s, style, c, align)
        } else {
            0.0
        }
    }

    fn measure(&mut self, s: &str, style: TextStyle) -> f32 {
        self.c.measure(s, style)
    }

    fn logo(&mut self, id: LogoId, r: RectF) {
        if self.admit(r) {
            self.c.logo(id, r);
        }
    }

    fn scale(&self) -> f32 {
        self.c.scale()
    }
}
