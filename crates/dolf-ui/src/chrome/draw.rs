//! Small drawing helpers shared by the chrome and the search bar.

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};

/// Draws the icon-font glyph `g` centred in `r`.
pub(crate) fn glyph(c: &mut dyn Canvas, r: RectF, g: char, style: TextStyle, color: Color) {
    let mut buf = [0u8; 4];
    c.text(r, g.encode_utf8(&mut buf), style, color, Align::Center);
}

/// A 1 DIP vertical hairline covering the column `x..x + 1` from `y0` to `y1`.
pub(super) fn vline(c: &mut dyn Canvas, x: f32, y0: f32, y1: f32, color: Color) {
    c.line((x + 0.5, y0), (x + 0.5, y1), 1.0, color);
}

/// A 1 DIP horizontal hairline covering the row `y..y + 1` from `x0` to `x1`.
pub(crate) fn hline(c: &mut dyn Canvas, x0: f32, x1: f32, y: f32, color: Color) {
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

/// Shorten absolute shell paths only at paint time. Keep custom titles and drive roots intact.
pub(super) fn shell_caption(title: &str) -> &str {
    let path = std::path::Path::new(title);
    if !path.is_absolute() {
        return title;
    }
    let Some(name) = path.file_name().and_then(std::ffi::OsStr::to_str) else {
        return title;
    };
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return path
            .file_stem()
            .and_then(std::ffi::OsStr::to_str)
            .unwrap_or(name);
    }
    name
}
