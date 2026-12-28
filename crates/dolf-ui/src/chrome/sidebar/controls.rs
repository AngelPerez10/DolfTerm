//! Drawing the buttons and the footer.

use dolf_render::{Align, Canvas, RectF, TextStyle};

use super::PAD;
use super::list::{LOGO, ROW_TITLE_GAP, ROW_TITLE_X};
use super::parts::{AGENT_STRIDE, SidebarParts};
use crate::chrome::ChromeState;
use crate::chrome::draw::{glyph, hline};
use crate::chrome::theme::{
    DISABLED, GLYPH_ADD, HAIRLINE, SURFACE_2, SURFACE_3, TEXT, TEXT_SECONDARY,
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
        TextStyle::Glyph,
        TEXT,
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
        TEXT_SECONDARY,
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
        TextStyle::Body,
        TEXT,
        Align::Start,
    );
}

pub(super) fn draw_folder_button(c: &mut dyn Canvas, r: RectF) {
    c.fill_round_rect(r, CONTROL_RADIUS, SURFACE_2);
    c.stroke_round_rect(
        RectF {
            x: r.x + 11.0,
            y: r.y + 13.0,
            w: 16.0,
            h: 12.0,
        },
        2.0,
        1.5,
        DISABLED,
    );
}

pub(super) fn draw_footer(c: &mut dyn Canvas, sb: RectF, parts: &SidebarParts, s: &ChromeState) {
    let x = sb.x + PAD;
    hline(c, x, x + parts.list.w, parts.footer_y, HAIRLINE);
    for (k, &id) in s.sidebar.agents.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let cx = x + 4.0 + 15.0 + k as f32 * AGENT_STRIDE;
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
            x: x + 6.0,
            y: y - 7.0,
            w: 15.0,
            h: 5.0,
        },
        1.0,
        1.5,
        DISABLED,
    );
    c.stroke_round_rect(
        RectF {
            x: x + 8.0,
            y: y - 2.0,
            w: 11.0,
            h: 9.0,
        },
        1.0,
        1.5,
        DISABLED,
    );
    c.text(
        RectF {
            x: x + 32.0,
            y: y - 10.0,
            w: (parts.list.w - 32.0 - 6.0).max(0.0),
            h: 20.0,
        },
        "Archived",
        TextStyle::Body,
        DISABLED,
        Align::Start,
    );
}
