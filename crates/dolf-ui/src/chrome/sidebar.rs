//! The sidebar: the sessions grouped by folder, the installed agents and the disabled controls
//! that arrive later (folder picker 3.4, search 3.3b, status filters Phase 4, archive).
//!
//! Measures are the prototype's, in DIPs: 10 DIP of padding, a 260 DIP interior, and the first
//! control 12 DIP below the title bar.
//!
//! Folder names and session titles are drawn, never logged (S17).
//!
//! The list does not scroll in 3.3a. When the rows do not fit above the footer, only the ones
//! that fit are drawn, and the list starts late enough that the active tab's row is always
//! among them (the same rule the tabs follow); the groups above are cut off.

mod controls;
mod list;
mod parts;
mod rows;
mod status;

use std::time::Duration;

use dolf_render::{Canvas, LogoId};

use super::draw::vline;
use super::theme::{BG, HAIRLINE};
use super::{ChromeHit, ChromeLayout, ChromeState};
use crate::PaneId;

pub use controls::{CONTROL_RADIUS, SEGMENT_PAD, SEGMENT_RADIUS};
use controls::{draw_folder_button, draw_footer, draw_new_session, draw_search, draw_segments};
use list::draw_list;
pub use list::{LOGO, ROW_AGE_PAD, ROW_LOGO_X, ROW_RADIUS, ROW_TITLE_GAP, ROW_TITLE_X};
pub(super) use parts::hit;
pub use parts::{
    AGENT_STRIDE, ARCHIVED_FROM_BOTTOM, BUTTON_GAP, BUTTON_H, CONTROL_GAP, FIELD_H, FOLDER_W,
    FOOTER_H, SidebarParts, TOP_GAP,
};
pub use rows::{display_title, group_rows, relative_age};
pub use status::{SPINNER_DOTS, STATUS, STATUS_OFFSET};

/// The agent CLIs looked for on `PATH`, with the logo that stands for each.
pub const AGENTS: [(&str, LogoId); 8] = [
    ("claude", LogoId::Claude),
    ("codex", LogoId::OpenAi),
    ("gemini", LogoId::Gemini),
    ("antigravity", LogoId::Antigravity),
    ("grok", LogoId::Grok),
    ("copilot", LogoId::Copilot),
    ("opencode", LogoId::Opencode),
    ("junie", LogoId::Junie),
];

/// Space between the sidebar edge and its controls.
pub const PAD: f32 = 10.0;

/// Height of a group header.
pub const HEADER_H: f32 = 28.0;

/// Height of a session row.
pub const ROW_H: f32 = 44.0;

/// Space above every group header but the first.
pub const GROUP_GAP: f32 = 8.0;

/// What the sidebar shows: one row per session and the agents found on `PATH`.
#[derive(Debug, Clone, Default)]
pub struct SidebarView {
    pub rows: Vec<SessionRow>,
    pub agents: Vec<LogoId>,
}

/// One session in the sidebar list.
#[derive(Debug, Clone)]
pub struct SessionRow {
    /// Index of the tab of the session.
    pub tab: usize,
    /// The pane of that tab the session runs in.
    pub pane: PaneId,
    /// The pane has its tab's focus: in the active tab, its row is the highlighted one.
    pub focused: bool,
    pub title: String,
    pub logo: LogoId,
    /// Last component of the folder the tab was started in.
    pub group: String,
    /// Time since the session last changed.
    pub age: Duration,
    /// What the agent of the session is doing.
    pub status: RowStatus,
}

/// What a session row says about its agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowStatus {
    /// No agent, or nothing to say: the title alone, centred.
    None,
    /// The agent is working: a spinner on the logo whose lit dot is `phase` (taken modulo
    /// [`SPINNER_DOTS`]), and a `Working` subtitle.
    Working { phase: u8 },
    /// The agent finished: a green dot on the logo and a green `Done` subtitle.
    Done,
}

/// Draws the sidebar of `l` in the state `s`; nothing when it is closed.
///
/// The folder button, the search box, the Waiting and Working segments and `Archived` are drawn
/// disabled and never show a hover: they have no behaviour yet. No counts are shown for them.
/// The prototype's shadow under the buttons is a translucent black over the black background,
/// so it is not drawn.
pub fn draw_sidebar(c: &mut dyn Canvas, l: &ChromeLayout, s: &ChromeState) {
    let (Some(sb), Some(parts)) = (l.sidebar, l.sidebar_parts) else {
        return;
    };
    c.fill_rect(sb, BG);
    vline(c, sb.x + sb.w, sb.y, sb.y + sb.h, HAIRLINE);

    draw_new_session(c, parts.new_session, s.hover == Some(ChromeHit::NewSession));
    draw_folder_button(c, parts.folder);
    draw_search(c, parts.search);
    draw_segments(c, parts.segments);
    draw_list(c, &parts, s);
    draw_footer(c, sb, &parts, s);
}

#[cfg(test)]
mod tests;
