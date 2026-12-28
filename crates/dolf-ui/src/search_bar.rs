//! The search bar of a terminal pane (`Ctrl+Shift+F`): where its parts go at the pane's top right
//! corner and how it is drawn.
//!
//! Security rule S27: the pattern is drawn, never logged.

mod access;
#[cfg(test)]
mod tests;

use dolf_render::{Align, Canvas, RectF, TextStyle};

use crate::chrome::draw::glyph;
use crate::chrome::theme::{
    BAR_BORDER, DISABLED, GLYPH_CLOSE, GLYPH_DOWN, GLYPH_UP, ICON, ICON_RADIUS, SURFACE_2,
    SURFACE_3, TEXT, TEXT_SECONDARY,
};
use crate::text_field::{FieldLayout, FieldView};

pub use access::search_name;

/// What the text says while it is empty.
const PLACEHOLDER: &str = "Find";

/// Widest the bar gets, and its height.
const BAR_W: f32 = 380.0;
const BAR_H: f32 = 36.0;
/// Space between the bar and the pane's edges.
const MARGIN: f32 = 8.0;
/// Corner radius of the bar.
const RADIUS: f32 = 8.0;
/// Space between the bar's edges and what is inside.
const PAD: f32 = 4.0;
/// Space before the text.
const TEXT_X: f32 = 12.0;
/// Side of the buttons.
const BUTTON: f32 = 28.0;
/// Width of the count ("3 of 27").
const COUNT_W: f32 = 92.0;
/// The count goes away before the text gets narrower than this.
const FIELD_MIN_W: f32 = 96.0;

/// An element of the bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchHit {
    Field,
    /// The next match: the one before in the history.
    Next,
    /// The previous match: the one after in the history.
    Previous,
    Close,
    /// The bar itself: it swallows the click.
    Bar,
}

/// Where the parts of the bar go, in DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SearchBarLayout {
    pub bar: RectF,
    /// The text.
    pub field: RectF,
    /// The count; empty in a narrow pane.
    pub count: RectF,
    pub next: RectF,
    pub previous: RectF,
    pub close: RectF,
}

impl SearchBarLayout {
    /// Places the bar in `pane`.
    #[must_use]
    pub fn compute(pane: RectF) -> SearchBarLayout {
        let w = BAR_W.min((pane.w - 2.0 * MARGIN).max(0.0));
        let bar = RectF {
            x: pane.x + pane.w - MARGIN - w,
            y: pane.y + MARGIN,
            w,
            h: BAR_H,
        };
        let side = BUTTON.min(((w - 2.0 * PAD) / 3.0).max(0.0));
        let button = |from_right: f32| RectF {
            x: bar.x + w - PAD - from_right * side,
            y: bar.y + (BAR_H - BUTTON) / 2.0,
            w: side,
            h: BUTTON,
        };
        let (next, previous, close) = (button(3.0), button(2.0), button(1.0));
        let left = bar.x + TEXT_X;
        let room = (next.x - PAD - left).max(0.0);
        let count_w = if room - COUNT_W >= FIELD_MIN_W {
            COUNT_W
        } else {
            0.0
        };
        SearchBarLayout {
            bar,
            field: RectF {
                x: left,
                w: room - count_w,
                ..bar
            },
            count: RectF {
                x: left + room - count_w,
                w: count_w,
                ..bar
            },
            next,
            previous,
            close,
        }
    }

    /// The element under `p`, if it is on the bar.
    #[must_use]
    pub fn hit(&self, p: (f32, f32)) -> Option<SearchHit> {
        if !self.bar.contains(p) {
            return None;
        }
        // The text answers from the bar's left edge.
        let text = RectF {
            x: self.bar.x,
            w: self.field.x + self.field.w - self.bar.x,
            ..self.bar
        };
        let part = [
            (self.next, SearchHit::Next),
            (self.previous, SearchHit::Previous),
            (self.close, SearchHit::Close),
            (text, SearchHit::Field),
        ]
        .into_iter()
        .find(|(r, _)| r.contains(p));
        Some(part.map_or(SearchHit::Bar, |(_, h)| h))
    }

    /// The rectangle of `hit`.
    #[must_use]
    pub fn rect_of(&self, hit: SearchHit) -> RectF {
        match hit {
            SearchHit::Field => self.field,
            SearchHit::Next => self.next,
            SearchHit::Previous => self.previous,
            SearchHit::Close => self.close,
            SearchHit::Bar => self.bar,
        }
    }
}

/// What the bar shows.
#[derive(Debug, Clone, Copy)]
pub struct SearchBarView<'a> {
    pub field: FieldView<'a>,
    /// "3 of 27", "No results" or nothing.
    pub count: &'a str,
    /// There are matches to go to.
    pub found: bool,
    pub hover: Option<SearchHit>,
    pub pressed: Option<SearchHit>,
}

/// Draws the bar; returns the layout of its text.
pub fn draw_search_bar(
    c: &mut dyn Canvas,
    l: &SearchBarLayout,
    v: &SearchBarView<'_>,
) -> FieldLayout {
    c.fill_round_rect(l.bar, RADIUS, SURFACE_2);
    c.stroke_round_rect(l.bar, RADIUS, 1.0, BAR_BORDER);
    let laid = v.field.draw(c, l.field, TextStyle::Body, PLACEHOLDER);
    if l.count.w > 0.0 && !v.count.is_empty() {
        c.text(
            l.count,
            v.count,
            TextStyle::Small,
            TEXT_SECONDARY,
            Align::End,
        );
    }
    for (r, hit, g, enabled) in [
        (l.next, SearchHit::Next, GLYPH_UP, v.found),
        (l.previous, SearchHit::Previous, GLYPH_DOWN, v.found),
        (l.close, SearchHit::Close, GLYPH_CLOSE, true),
    ] {
        let lit = enabled && (v.hover == Some(hit) || v.pressed == Some(hit));
        if lit {
            c.fill_round_rect(r, ICON_RADIUS, SURFACE_3);
        }
        let color = match (enabled, lit) {
            (false, _) => DISABLED,
            (true, true) => TEXT,
            (true, false) => ICON,
        };
        glyph(c, r, g, TextStyle::Glyph, color);
    }
    laid
}
