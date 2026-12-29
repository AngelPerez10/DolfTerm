//! Drawing the session list.

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use super::parts::SidebarParts;
use super::rows::{ListItem, display_title, list_items, live_groups, relative_age};
use super::status::{STATUS, STATUS_OFFSET, draw_done_dot, draw_spinner};
use super::{RowStatus, SessionRow};
use crate::chrome::draw::{glyph, shell_caption};
use crate::chrome::theme::{
    ACCENT, BG, DONE_GREEN, GLYPH_FOLDER, SESSION_ACTIVE, SESSION_META, SESSION_TEXT, TAB_HOVER,
    TEXT, TEXT_SECONDARY, USAGE_ACTIVE_GLYPH,
};
use crate::chrome::{ChromeHit, ChromeState, filter};

/// What the list says without sessions.
pub(in crate::chrome) const NOTHING_RUNS: [&str; 2] = [
    "No agents running",
    "Start Claude Code, Codex, Gemini\u{2026} in any tab",
];

/// Corner radius of the row fills.
pub const ROW_RADIUS: f32 = 8.0;

/// Side of the logos (rows and footer).
pub const LOGO: f32 = 16.0;

/// Offset of the row logo from the left edge of the row.
pub const ROW_LOGO_X: f32 = 16.0;

/// Offset of the row title (and of the button and search labels) from the left edge.
pub const ROW_TITLE_X: f32 = 42.0;

/// Space between the age and the right edge of a row.
pub const ROW_AGE_PAD: f32 = 12.0;

/// Space after a title before the text that follows it.
pub const ROW_TITLE_GAP: f32 = 8.0;

/// Offset and height of the title of a row with a status.
const STATUS_TITLE_Y: f32 = 4.0;
const STATUS_TITLE_H: f32 = 18.0;

/// Offset and height of the status subtitle.
const SUBTITLE_Y: f32 = 23.0;
const SUBTITLE_H: f32 = 16.0;

pub(super) fn draw_list(c: &mut dyn Canvas, parts: &SidebarParts, s: &ChromeState) {
    let items = list_items(parts.list, s);
    if items.is_empty() {
        if s.sidebar.filter.hidden > 0 {
            filter::draw_no_matches(c, parts.list);
        } else {
            draw_empty(c, parts.list);
        }
        return;
    }
    let groups = live_groups(s);
    for item in items {
        match item {
            ListItem::Header { group, rect } => {
                let name = groups.get(group).map_or("", |(name, _)| name.as_str());
                glyph(
                    c,
                    RectF {
                        x: rect.x + 4.0,
                        w: 20.0,
                        ..rect
                    },
                    GLYPH_FOLDER,
                    TextStyle::Glyph,
                    SESSION_META,
                );
                c.text(
                    RectF {
                        x: rect.x + 28.0,
                        w: (rect.w - 36.0).max(0.0),
                        ..rect
                    },
                    name,
                    TextStyle::Label,
                    SESSION_META,
                    Align::Start,
                );
            }
            ListItem::Row { row, rect } => draw_row(c, s, row, rect),
        }
    }
}

/// Whether `row` is the row of the active tab's focused pane.
pub(in crate::chrome) fn is_active(s: &ChromeState, row: &SessionRow) -> bool {
    row.tab == s.active && row.focused
}

/// What a row says under its title.
pub(in crate::chrome) fn status_label(status: RowStatus) -> Option<&'static str> {
    match status {
        RowStatus::None => None,
        RowStatus::Working { .. } => Some("Working"),
        RowStatus::Done => Some("Done"),
    }
}

fn draw_row(c: &mut dyn Canvas, s: &ChromeState, row: usize, r: RectF) {
    let view = &s.sidebar.rows[row];
    let hovered = s.hover
        == Some(ChromeHit::SessionRow {
            tab: view.tab,
            pane: view.pane,
        });
    let active = is_active(s, view);
    let fill = if active {
        SESSION_ACTIVE
    } else if hovered {
        TAB_HOVER
    } else {
        BG
    };
    if fill != BG {
        c.fill_round_rect(r, ROW_RADIUS, fill);
    }
    if active {
        c.fill_round_rect(
            RectF {
                x: r.x + 4.0,
                y: r.y + (r.h - 18.0) / 2.0,
                w: 3.0,
                h: 18.0,
            },
            1.5,
            ACCENT,
        );
    }
    draw_session_logo(c, view, r, fill);
    let age = relative_age(view.age);
    let age_w = c.measure(&age, TextStyle::Small).ceil();
    let age_x = r.x + r.w - ROW_AGE_PAD - age_w;
    c.text(
        RectF {
            x: age_x,
            w: age_w,
            ..r
        },
        &age,
        TextStyle::Small,
        SESSION_META,
        Align::End,
    );
    let fg: Color = if active { TEXT } else { SESSION_TEXT };
    let column = RectF {
        x: r.x + ROW_TITLE_X,
        w: (age_x - ROW_TITLE_GAP - r.x - ROW_TITLE_X).max(0.0),
        ..r
    };
    let title = if view.logo == LogoId::Terminal {
        shell_caption(&view.title)
    } else {
        display_title(&view.title, true)
    };
    let Some(label) = status_label(view.status) else {
        c.text(column, title, TextStyle::Body, fg, Align::Start);
        return;
    };
    c.text(
        RectF {
            y: r.y + STATUS_TITLE_Y,
            h: STATUS_TITLE_H,
            ..column
        },
        title,
        TextStyle::Body,
        fg,
        Align::Start,
    );
    c.text(
        RectF {
            y: r.y + SUBTITLE_Y,
            h: SUBTITLE_H,
            ..column
        },
        label,
        TextStyle::Small,
        if view.status == RowStatus::Done {
            DONE_GREEN
        } else {
            USAGE_ACTIVE_GLYPH
        },
        Align::Start,
    );
}

fn draw_session_logo(c: &mut dyn Canvas, view: &SessionRow, r: RectF, fill: Color) {
    let logo = RectF {
        x: r.x + ROW_LOGO_X,
        y: r.y + (r.h - LOGO) / 2.0,
        w: LOGO,
        h: LOGO,
    };
    c.logo(view.logo, logo);
    let status = RectF {
        x: logo.x + logo.w - STATUS + STATUS_OFFSET,
        y: logo.y - STATUS_OFFSET,
        w: STATUS,
        h: STATUS,
    };
    match view.status {
        RowStatus::None => {}
        RowStatus::Working { phase } => draw_spinner(c, status, phase, fill),
        RowStatus::Done => draw_done_dot(c, status, fill),
    }
}

fn draw_empty(c: &mut dyn Canvas, list: RectF) {
    let mid = list.y + list.h / 2.0;
    let line = |y: f32| RectF {
        x: list.x,
        y: y - 10.0,
        w: list.w,
        h: 20.0,
    };
    c.text(
        line(mid - 10.0),
        NOTHING_RUNS[0],
        TextStyle::BodyMed,
        TEXT,
        Align::Center,
    );
    c.text(
        line(mid + 10.0),
        NOTHING_RUNS[1],
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::Center,
    );
}
