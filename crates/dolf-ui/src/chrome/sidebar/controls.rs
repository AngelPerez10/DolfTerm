//! Drawing the buttons and the footer.

use dolf_render::{Align, Canvas, LogoId, RectF, TextStyle};

use super::list::{LOGO, ROW_TITLE_GAP, ROW_TITLE_X};
use super::parts::SidebarParts;
use crate::chrome::ChromeState;
use crate::chrome::draw::{glyph, hline};
use crate::chrome::theme::{
    GLYPH_EDIT, GLYPH_FOLDER, HAIRLINE, LABEL, SESSION_ACTIVE, SESSION_META, SURFACE_2, TEXT,
};

/// Corner radius of the buttons, the search box and the segmented control.
pub const CONTROL_RADIUS: f32 = 8.0;

/// Corner radius of a segment of the segmented control.
pub const SEGMENT_RADIUS: f32 = 5.0;

/// Padding inside the segmented control.
pub const SEGMENT_PAD: f32 = 3.0;

pub(super) fn draw_new_session(c: &mut dyn Canvas, r: RectF, hot: bool) {
    c.fill_round_rect(
        r,
        CONTROL_RADIUS,
        if hot { SESSION_ACTIVE } else { SURFACE_2 },
    );
    glyph(
        c,
        RectF {
            x: r.x + 10.0,
            y: r.y,
            w: 20.0,
            h: r.h,
        },
        GLYPH_EDIT,
        TextStyle::GlyphLarge,
        LABEL,
    );
    let shortcut = "Ctrl+Shift+T";
    let shortcut_w = c.measure(shortcut, TextStyle::Small).ceil();
    let shortcut_x = r.x + r.w - 12.0 - shortcut_w;
    c.text(
        RectF {
            x: shortcut_x,
            y: r.y,
            w: shortcut_w,
            h: r.h,
        },
        shortcut,
        TextStyle::Small,
        SESSION_META,
        Align::End,
    );
    c.text(
        RectF {
            x: r.x + ROW_TITLE_X,
            y: r.y,
            w: (shortcut_x - ROW_TITLE_GAP - r.x - ROW_TITLE_X).max(0.0),
            h: r.h,
        },
        "New session",
        TextStyle::BodySemi,
        TEXT,
        Align::Start,
    );
}

pub(super) fn draw_folder_button(c: &mut dyn Canvas, r: RectF, hot: bool) {
    let fill = if hot { SESSION_ACTIVE } else { SURFACE_2 };
    c.fill_round_rect(r, CONTROL_RADIUS, fill);
    glyph(c, r, GLYPH_FOLDER, TextStyle::GlyphLarge, LABEL);
}

pub(super) fn draw_footer(c: &mut dyn Canvas, sb: RectF, parts: &SidebarParts, s: &ChromeState) {
    hline(c, sb.x, sb.x + sb.w, parts.footer_y, HAIRLINE);
    for (k, &id) in s.sidebar.agents.iter().enumerate() {
        draw_agent(c, id, super::quota::center(parts, k));
    }
}

/// The logo of an agent in the footer.
pub(super) fn draw_agent(c: &mut dyn Canvas, id: LogoId, (x, y): (f32, f32)) {
    c.logo(
        id,
        RectF {
            x: x - LOGO / 2.0,
            y: y - LOGO / 2.0,
            w: LOGO,
            h: LOGO,
        },
    );
}
