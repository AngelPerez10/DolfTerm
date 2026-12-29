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

/// Space for a 12 DIP branch mark and the gap before its label.
pub(crate) const BRANCH_MARK: f32 = 18.0;

/// Use the same fork and label for the terminal and the new-session view.
/// In a narrow chip the name takes precedence over the mark.
pub(crate) fn branch_chip(c: &mut dyn Canvas, chip: RectF, name: &str) {
    use super::theme::SURFACE_3;

    c.fill_round_rect(chip, 5.0, SURFACE_3);
    let mut label = chip;
    label.x += 8.0;
    label.w = (label.w - 16.0).max(0.0);
    branch_label(c, label, name);
}

/// A plain branch label shared by the project chip and the new session header.
pub(crate) fn branch_label(c: &mut dyn Canvas, mut label: RectF, name: &str) {
    use super::theme::{LABEL, SESSION_META};

    if label.w >= BRANCH_MARK + c.measure(name, TextStyle::Small) {
        let x = label.x + 2.0;
        let y = label.y + label.h / 2.0;
        c.line((x, y - 3.0), (x, y + 3.0), 1.3, SESSION_META);
        c.line((x, y + 1.0), (x + 8.0, y - 1.0), 1.3, SESSION_META);
        c.line((x + 8.0, y - 1.0), (x + 8.0, y - 3.0), 1.3, SESSION_META);
        for (cx, cy) in [(x, y - 4.5), (x, y + 4.5), (x + 8.0, y - 4.5)] {
            let node = RectF {
                x: cx - 1.6,
                y: cy - 1.6,
                w: 3.2,
                h: 3.2,
            };
            c.stroke_round_rect(node, 1.6, 1.2, LABEL);
        }
        label.x += BRANCH_MARK;
        label.w -= BRANCH_MARK;
    }
    c.text(label, name, TextStyle::Small, LABEL, Align::Start);
}
