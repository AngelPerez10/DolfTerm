//! Where the parts of the sidebar are, and what is under the pointer.

use dolf_render::RectF;

use super::PAD;
use super::rows::{ListItem, list_items};
use crate::chrome::{ChromeHit, ChromeLayout, ChromeState, filter};

/// Gap between the title bar and the first control.
pub const TOP_GAP: f32 = 12.0;

/// Height of the New session and folder buttons.
pub const BUTTON_H: f32 = 38.0;

/// Width of the folder button (a square).
pub const FOLDER_W: f32 = 38.0;

/// Gap between the New session and folder buttons.
pub const BUTTON_GAP: f32 = 8.0;

/// Height of the search box and of the segmented control.
pub const FIELD_H: f32 = 36.0;

/// Vertical gap between the controls above the list.
pub const CONTROL_GAP: f32 = 10.0;

/// Distance from the bottom of the sidebar to the footer hairline.
pub const FOOTER_H: f32 = 84.0;

/// Distance between the left edges of two footer logos.
pub const AGENT_STRIDE: f32 = 33.0;

/// Distance from the bottom of the sidebar to the centre of the `Archived` line.
pub const ARCHIVED_FROM_BOTTOM: f32 = 22.0;

/// Space between the list and the footer hairline.
const LIST_BOTTOM_GAP: f32 = 8.0;

/// Where the fixed parts of an open sidebar go, in DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidebarParts {
    pub new_session: RectF,
    /// Disabled until 3.4.
    pub folder: RectF,
    pub search: RectF,
    /// All / Waiting / Working.
    pub segments: RectF,
    /// Where the groups and rows go.
    pub list: RectF,
    /// Row `y` of the footer hairline.
    pub footer_y: f32,
    /// Row `y` of the centre of the `Archived` line.
    pub archived_y: f32,
}

impl SidebarParts {
    /// Places the parts in the sidebar rectangle `sb`.
    #[must_use]
    pub fn compute(sb: RectF) -> SidebarParts {
        let x = sb.x + PAD;
        let w = (sb.w - 2.0 * PAD).max(0.0);
        let y = sb.y + TOP_GAP;
        let folder_w = FOLDER_W.min(w);
        let new_w = (w - folder_w - BUTTON_GAP).max(0.0);
        let search_y = y + BUTTON_H + CONTROL_GAP;
        let segments_y = search_y + FIELD_H + CONTROL_GAP;
        let list_y = segments_y + FIELD_H + CONTROL_GAP + 2.0;
        let footer_y = sb.y + sb.h - FOOTER_H;
        SidebarParts {
            new_session: RectF {
                x,
                y,
                w: new_w,
                h: BUTTON_H,
            },
            folder: RectF {
                x: x + w - folder_w,
                y,
                w: folder_w,
                h: BUTTON_H,
            },
            search: RectF {
                x,
                y: search_y,
                w,
                h: FIELD_H,
            },
            segments: RectF {
                x,
                y: segments_y,
                w,
                h: FIELD_H,
            },
            list: RectF {
                x,
                y: list_y,
                w,
                h: (footer_y - LIST_BOTTOM_GAP - list_y).max(0.0),
            },
            footer_y,
            archived_y: sb.y + sb.h - ARCHIVED_FROM_BOTTOM,
        }
    }
}

/// The sidebar element under `p`: a button or a session row; `None` elsewhere, including the
/// footer and the group headers. The folder button and Waiting answer, but do nothing yet.
pub(in crate::chrome) fn hit(
    l: &ChromeLayout,
    s: &ChromeState,
    p: (f32, f32),
) -> Option<ChromeHit> {
    let parts = l.sidebar_parts?;
    if parts.new_session.contains(p) {
        return Some(ChromeHit::NewSession);
    }
    if parts.folder.contains(p) {
        return Some(ChromeHit::Folder);
    }
    if let Some(hit) = filter::hit(&parts, p) {
        return Some(hit);
    }
    list_items(parts.list, s)
        .into_iter()
        .find_map(|it| match it {
            ListItem::Row { row, rect } if rect.contains(p) => {
                let r = &s.sidebar.rows[row];
                Some(ChromeHit::SessionRow {
                    tab: r.tab,
                    pane: r.pane,
                })
            }
            _ => None,
        })
}
