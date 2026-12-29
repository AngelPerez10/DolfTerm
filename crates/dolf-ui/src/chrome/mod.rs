//! The window chrome: the title bar with the tabs, the caption buttons and the sidebar.
//!
//! [`ChromeLayout`] places every element in DIPs for a client size, answers which element is
//! under a point and gives the window the title-bar regions in physical pixels;
//! [`draw_title_bar`] draws the bar onto a [`dolf_render::Canvas`]. Nothing here touches the GPU
//! or the window, so all of it is tested with a recording canvas.
//!
//! Tab titles are drawn, never logged (S17).

mod access;
pub(crate) mod draw;
mod filter;
mod layout;
mod names;
#[cfg(any(test, feature = "test-support"))]
pub mod recorder;
pub mod sidebar;
pub mod theme;
mod titlebar;
mod tooltip;

pub use access::ChromeAccess;
pub use filter::{FilterView, RowFilter, StatusCounts, StatusFilter};
pub use layout::ChromeLayout;
pub use names::{ChromeNow, chrome_name};
pub use sidebar::{
    AGENTS, RowStatus, SessionRow, SidebarParts, SidebarView, agent_label, display_title,
    draw_sidebar, group_rows, relative_age,
};
pub use titlebar::{draw_title_bar, tab_label};
pub use tooltip::draw_tooltip;

use dolf_render::LogoId;
use dolf_window::CaptionButton;

use crate::PaneId;

/// What kind of view a tab holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKind {
    Terminal,
    NewSession,
    Usage,
}

/// What a tab shows.
#[derive(Debug, Clone)]
pub struct TabView {
    /// Already sanitised by `dolf-term`; see [`tab_label`] for an empty title.
    pub title: String,
    /// Always [`LogoId::Terminal`] for now.
    pub logo: LogoId,
    /// The tab rang its bell while it was not active.
    pub bell: bool,
    /// Decides the icon: the logo for a terminal, a glyph for a view.
    pub kind: TabKind,
}

/// Everything the chrome needs to draw a frame besides its layout.
#[derive(Debug, Clone, Default)]
// Independent window and view flags; a state machine would not model them better.
#[allow(clippy::struct_excessive_bools)]
pub struct ChromeState {
    pub tabs: Vec<TabView>,
    /// Index of the active tab in `tabs`.
    pub active: usize,
    /// Where the left edge of the active tab is, in DIPs, while it is dragged (E18).
    pub dragged_x: Option<f32>,
    pub sidebar_open: bool,
    pub maximized: bool,
    /// The window has the keyboard focus.
    pub focused: bool,
    /// The element under the pointer.
    pub hover: Option<ChromeHit>,
    /// The element the pointer went down on, until it goes up.
    pub pressed: Option<ChromeHit>,
    pub sidebar: SidebarView,
    /// The active tab is the Agent usage view.
    pub usage_active: bool,
}

/// An element of the chrome the pointer can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChromeHit {
    SidebarToggle,
    /// A tab, by its index in [`ChromeState::tabs`].
    Tab(usize),
    /// The close glyph of a tab.
    TabClose(usize),
    NewTab,
    Usage,
    Caption(CaptionButton),
    /// Sidebar controls.
    NewSession,
    /// Chooses the folder of a new session.
    Folder,
    /// The search box: a press puts the caret in it.
    Search,
    /// A segment of the status control.
    Status(StatusFilter),
    /// A session row of the sidebar: the index of its tab and its pane.
    SessionRow {
        tab: usize,
        pane: PaneId,
    },
}
