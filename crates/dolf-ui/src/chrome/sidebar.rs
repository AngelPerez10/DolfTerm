//! The sidebar: the sessions grouped by folder, the installed agents and the buttons that
//! open a session. The search box and the status control are in
//! `filter`.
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
pub mod quota;
mod rows;
mod status;

use std::time::Duration;

use dolf_render::{Canvas, LogoId};

use super::draw::vline;
use super::theme::{HAIRLINE, SURFACE_1};
use super::{ChromeHit, ChromeLayout, ChromeState, FilterView, filter};
use crate::PaneId;
use crate::text_field::{FieldLayout, FieldView};

pub use controls::{CONTROL_RADIUS, SEGMENT_PAD, SEGMENT_RADIUS};
use controls::{draw_agent, draw_folder_button, draw_footer, draw_new_session};
use list::draw_list;
pub use list::{LOGO, ROW_AGE_PAD, ROW_LOGO_X, ROW_RADIUS, ROW_TITLE_GAP, ROW_TITLE_X};
pub(super) use list::{NOTHING_RUNS, is_active, status_label};
pub(super) use parts::hit;
pub use parts::{
    AGENT_STRIDE, BUTTON_GAP, BUTTON_H, CONTROL_GAP, FIELD_H, FOLDER_W, FOOTER_H, SidebarParts,
    TOP_GAP,
};
pub(super) use rows::{ListItem, folded, list_items, live_groups};
pub use rows::{display_title, group_rows, relative_age};
pub use status::{SPINNER_DOTS, STATUS, STATUS_OFFSET};
pub(super) use status::{draw_badge, draw_mark};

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

/// What the agent with this logo is called where there is room for its whole name.
#[must_use]
pub fn agent_label(logo: LogoId) -> &'static str {
    match logo {
        LogoId::Claude => "Claude Code",
        LogoId::OpenAi => "Codex CLI",
        _ => {
            let agent = AGENTS.iter().find(|(_, id)| *id == logo);
            agent.map_or("Agent", |(name, _)| name)
        }
    }
}

/// Space between the sidebar edge and its controls.
pub const PAD: f32 = 10.0;

/// Height of a group header.
pub const HEADER_H: f32 = 28.0;

/// Height of a session row.
pub const ROW_H: f32 = 44.0;

/// Space above every group header but the first.
pub const GROUP_GAP: f32 = 8.0;

/// What the sidebar shows: one row per session the filter leaves and the agents found on `PATH`.
#[derive(Debug, Clone, Default)]
pub struct SidebarView {
    pub rows: Vec<SessionRow>,
    pub agents: Vec<LogoId>,
    pub filter: FilterView,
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
    /// Last component of the folder the shell is in.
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
    /// The user saw that it finished, and has not answered: a `Waiting` subtitle.
    Waiting,
}

impl RowStatus {
    /// Whether the agent stopped and it is the user's turn.
    pub(super) fn is_waiting(self) -> bool {
        matches!(self, RowStatus::Done | RowStatus::Waiting)
    }

    pub(super) fn is_working(self) -> bool {
        matches!(self, RowStatus::Working { .. })
    }
}

/// Draws the sidebar of `l` in the state `s`, with the text of `search` in its box; returns the
/// layout of that text. Nothing when it is closed.
pub fn draw_sidebar(
    c: &mut dyn Canvas,
    l: &ChromeLayout,
    s: &ChromeState,
    search: &FieldView<'_>,
) -> Option<FieldLayout> {
    let (sb, parts) = l.sidebar.zip(l.sidebar_parts)?;
    c.fill_rect(sb, SURFACE_1);
    vline(c, sb.x + sb.w, sb.y, sb.y + sb.h, HAIRLINE);

    draw_new_session(c, parts.new_session, s.hover == Some(ChromeHit::NewSession));
    draw_folder_button(c, parts.folder, s.hover == Some(ChromeHit::Folder));
    let laid = filter::draw_search(c, parts.search, search);
    filter::draw_segments(c, parts.segments, &s.sidebar.filter, s.hover);
    draw_list(c, &parts, s);
    draw_footer(c, sb, &parts, s);
    Some(laid)
}

#[cfg(test)]
mod tests;
