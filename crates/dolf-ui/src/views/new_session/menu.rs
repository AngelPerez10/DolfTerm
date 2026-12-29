//! The menus of the selectors: where their rows go and how they are drawn.

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use super::{LOGO, NewSessionHit, NewSessionModel, Permissions, rect};
use crate::chrome::theme::{
    ICON_RADIUS, LIMIT_HIGH, MUTED_LABEL, ROW_HOVER, TEXT, TEXT_SECONDARY, TOOLTIP_BG,
    TOOLTIP_STROKE,
};

/// Which menu is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Agent,
    Permissions,
}

/// What the menu says without any agent.
pub(super) const NO_AGENTS: &str = "No agents found";

const MENU_ROW_H: f32 = 32.0;
const MENU_MIN_W: f32 = 180.0;
const MENU_RADIUS: f32 = 8.0;
const PAD: f32 = 10.0;
/// Space between a menu and its selector, and between the menu and the pane's edges.
const MENU_GAP: f32 = 4.0;

/// The `count` rows of the menu of `selector`, inside `column`: below the selector if they fit in
/// `pane`, else above it, else as low as the pane allows (over the selector), so every row stays
/// on screen and can be picked. Rows keep their height; only a pane shorter than the whole menu
/// (never at the minimum window size with the eight known agents) lets the last rows out.
pub(super) fn rows(pane: RectF, column: RectF, selector: RectF, count: usize) -> Vec<RectF> {
    let width = selector.w.max(MENU_MIN_W).min(column.w);
    let left = selector.x.min(column.x + column.w - width);
    let height = |rows: usize| {
        #[allow(clippy::cast_precision_loss)]
        let rows = rows as f32;
        rows * MENU_ROW_H
    };
    let h = height(count);
    let (top, bottom) = (pane.y + MENU_GAP, pane.y + pane.h - MENU_GAP);
    let below = selector.y + selector.h + MENU_GAP;
    let above = selector.y - MENU_GAP - h;
    let y = if below + h <= bottom {
        below
    } else if above >= top {
        above
    } else {
        (bottom - h).max(top)
    };
    (0..count)
        .map(|i| rect(left, y + height(i), width, MENU_ROW_H))
        .collect()
}

/// One row to draw.
struct Row<'a> {
    label: &'a str,
    logo: Option<LogoId>,
    hit: NewSessionHit,
    color: Color,
}

/// Draws the open menu in `rows`, on top of everything.
pub(super) fn draw_menu(c: &mut dyn Canvas, rows: &[RectF], m: &NewSessionModel) {
    let (Some(menu), Some(first), Some(last)) = (m.menu, rows.first(), rows.last()) else {
        return;
    };
    let panel = rect(first.x, first.y, first.w, last.y + last.h - first.y);
    c.fill_round_rect(panel, MENU_RADIUS, TOOLTIP_BG);
    c.stroke_round_rect(panel, MENU_RADIUS, 1.0, TOOLTIP_STROKE);
    let shade = |chosen| if chosen { TEXT } else { TEXT_SECONDARY };
    match menu {
        Menu::Agent if m.agents.is_empty() => {
            c.text(
                *first,
                NO_AGENTS,
                TextStyle::Body,
                MUTED_LABEL,
                Align::Center,
            );
        }
        Menu::Agent => {
            for (i, ((name, logo), r)) in m.agents.iter().zip(rows).enumerate() {
                let row = Row {
                    label: name,
                    logo: Some(*logo),
                    hit: NewSessionHit::AgentItem(i),
                    color: shade(m.selected == Some(i)),
                };
                draw_row(c, *r, &row, m);
            }
        }
        Menu::Permissions => {
            for (mode, r) in Permissions::ALL.into_iter().zip(rows) {
                let row = Row {
                    label: mode.label(),
                    logo: None,
                    hit: NewSessionHit::PermissionsItem(mode),
                    color: match mode {
                        Permissions::Full => LIMIT_HIGH,
                        _ => shade(m.permissions == mode),
                    },
                };
                draw_row(c, *r, &row, m);
            }
        }
    }
}

fn draw_row(c: &mut dyn Canvas, r: RectF, row: &Row<'_>, m: &NewSessionModel) {
    if m.hover == Some(row.hit) {
        c.fill_round_rect(r.inset(2.0), ICON_RADIUS, ROW_HOVER);
    }
    let mut x = r.x + PAD;
    if let Some(logo) = row.logo {
        c.logo(logo, rect(x, r.y + (r.h - LOGO) / 2.0, LOGO, LOGO));
        x += LOGO + 8.0;
    }
    c.text(
        rect(x, r.y, (r.x + r.w - PAD - x).max(0.0), r.h),
        row.label,
        TextStyle::Body,
        row.color,
        Align::Start,
    );
}
