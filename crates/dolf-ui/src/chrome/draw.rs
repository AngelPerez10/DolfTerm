//! Small drawing helpers shared by the title bar and the sidebar.

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};

/// Draws the icon-font glyph `g` centred in `r`.
pub(super) fn glyph(c: &mut dyn Canvas, r: RectF, g: char, style: TextStyle, color: Color) {
    let mut buf = [0u8; 4];
    c.text(r, g.encode_utf8(&mut buf), style, color, Align::Center);
}

/// A 1 DIP vertical hairline covering the column `x..x + 1` from `y0` to `y1`.
pub(super) fn vline(c: &mut dyn Canvas, x: f32, y0: f32, y1: f32, color: Color) {
    c.line((x + 0.5, y0), (x + 0.5, y1), 1.0, color);
}

/// A 1 DIP horizontal hairline covering the row `y..y + 1` from `x0` to `x1`.
pub(super) fn hline(c: &mut dyn Canvas, x0: f32, x1: f32, y: f32, color: Color) {
    c.line((x0, y + 0.5), (x1, y + 0.5), 1.0, color);
}

/// The square of side `side` centred in `r`.
pub(super) fn centered_square(r: RectF, side: f32) -> RectF {
    RectF {
        x: r.x + (r.w - side) / 2.0,
        y: r.y + (r.h - side) / 2.0,
        w: side,
        h: side,
    }
}
