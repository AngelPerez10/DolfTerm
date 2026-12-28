//! Drawing the buttons, the search box, the segments and the footer.

use dolf_render::{Align, Canvas, RectF, TextStyle};

use super::PAD;
use super::list::{LOGO, ROW_TITLE_GAP, ROW_TITLE_X};
use super::parts::{AGENT_STRIDE, SidebarParts};
use crate::chrome::ChromeState;
use crate::chrome::draw::{glyph, hline};
use crate::chrome::theme::{
    CHIP_BORDER, DISABLED, GLYPH_ADD, HAIRLINE, SEARCH_BORDER, SURFACE_1, SURFACE_2, SURFACE_3,
    TEXT, TEXT_SECONDARY,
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

pub(super) fn draw_search(c: &mut dyn Canvas, r: RectF) {
    c.fill_round_rect(r, CONTROL_RADIUS, SURFACE_1);
    c.stroke_round_rect(r, CONTROL_RADIUS, 1.0, SEARCH_BORDER);
    c.stroke_round_rect(
        RectF {
            x: r.x + 13.0,
            y: r.y + 12.0,
            w: 10.0,
            h: 10.0,
        },
        5.0,
        1.5,
        DISABLED,
    );
    c.line(
        (r.x + 21.5, r.y + 20.5),
        (r.x + 25.0, r.y + 24.0),
        1.5,
        DISABLED,
    );
    c.text(
        RectF {
            x: r.x + ROW_TITLE_X,
            y: r.y,
            w: (r.w - ROW_TITLE_X - 40.0).max(0.0),
            h: r.h,
        },
        "Search agents",
        TextStyle::Body,
        DISABLED,
        Align::Start,
    );
    let chip = RectF {
        x: r.x + r.w - 28.0,
        y: r.y + 9.0,
        w: 18.0,
        h: 18.0,
    };
    c.stroke_round_rect(chip, 4.0, 1.0, CHIP_BORDER);
    c.text(chip, "/", TextStyle::Tiny, DISABLED, Align::Center);
}

pub(super) fn draw_segments(c: &mut dyn Canvas, r: RectF) {
    c.fill_round_rect(r, CONTROL_RADIUS, SURFACE_1);
    let w = (r.w - 4.0 * SEGMENT_PAD) / 3.0;
    for (i, (label, selected)) in [("All", true), ("Waiting", false), ("Working", false)]
        .into_iter()
        .enumerate()
    {
        #[allow(clippy::cast_precision_loss)]
        let seg = RectF {
            x: r.x + SEGMENT_PAD + i as f32 * (w + SEGMENT_PAD),
            y: r.y + SEGMENT_PAD,
            w,
            h: r.h - 2.0 * SEGMENT_PAD,
        };
        let color = if selected {
            c.fill_round_rect(seg, SEGMENT_RADIUS, SURFACE_3);
            TEXT
        } else {
            DISABLED
        };
        c.text(seg, label, TextStyle::Body, color, Align::Center);
    }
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
