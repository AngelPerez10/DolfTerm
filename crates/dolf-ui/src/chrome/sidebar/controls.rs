//! Drawing the buttons and the footer.

use dolf_render::{Align, Canvas, RectF, TextStyle};

use super::PAD;
use super::list::{LOGO, ROW_TITLE_GAP, ROW_TITLE_X};
use super::parts::{AGENT_STRIDE, SidebarParts};
use crate::chrome::ChromeState;
use crate::chrome::draw::{glyph, hline};
use crate::chrome::theme::{
    ACCENT, DISABLED, GLYPH_ADD, GLYPH_FOLDER, HAIRLINE, MUTED_LABEL, SESSION_META, SURFACE_1,
    SURFACE_2, SURFACE_3, TEXT,
};

/// Corner radius of the buttons, the search box and the segmented control.
pub const CONTROL_RADIUS: f32 = 8.0;

/// Corner radius of a segment of the segmented control.
pub const SEGMENT_RADIUS: f32 = 5.0;

/// Padding inside the segmented control.
pub const SEGMENT_PAD: f32 = 3.0;

pub(super) fn draw_new_session(c: &mut dyn Canvas, r: RectF, hot: bool) {
    c.fill_round_rect(r, CONTROL_RADIUS, if hot { SURFACE_3 } else { SURFACE_2 });
    glyph(
        c,
        RectF {
            x: r.x + 10.0,
            y: r.y,
            w: 20.0,
            h: r.h,
        },
        GLYPH_ADD,
        TextStyle::GlyphLarge,
        ACCENT,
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

pub(super) fn draw_folder_button(c: &mut dyn Canvas, r: RectF) {
    c.fill_round_rect(r, CONTROL_RADIUS, SURFACE_1);
    glyph(c, r, GLYPH_FOLDER, TextStyle::GlyphLarge, DISABLED);
}

pub(super) fn draw_footer(c: &mut dyn Canvas, sb: RectF, parts: &SidebarParts, s: &ChromeState) {
    let x = sb.x + PAD;
    hline(c, x, x + parts.list.w, parts.footer_y, HAIRLINE);
    for (k, &id) in s.sidebar.agents.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let cx = x + 20.0 + k as f32 * AGENT_STRIDE;
        c.logo(
            id,
            RectF {
                x: cx - LOGO / 2.0,
                y: parts.footer_y + 25.0 - LOGO / 2.0,
                w: LOGO,
                h: LOGO,
            },
        );
    }
    let y = parts.archived_y;
    c.stroke_round_rect(
        RectF {
            x: x + 12.5,
            y: y - 6.5,
            w: 15.0,
            h: 4.0,
        },
        1.0,
        1.0,
        DISABLED,
    );
    c.stroke_round_rect(
        RectF {
            x: x + 14.0,
            y: y - 2.5,
            w: 12.0,
            h: 9.0,
        },
        1.0,
        1.0,
        DISABLED,
    );
    hline(c, x + 18.0, x + 22.0, y + 0.5, DISABLED);
    c.text(
        RectF {
            x: x + ROW_TITLE_X,
            y: y - 10.0,
            w: (parts.list.w - ROW_TITLE_X - 6.0).max(0.0),
            h: 20.0,
        },
        "Archived",
        TextStyle::Small,
        MUTED_LABEL,
        Align::Start,
    );
}
