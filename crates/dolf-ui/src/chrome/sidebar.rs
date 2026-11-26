//! The sidebar: what it shows. Its drawing and hit testing arrive with the sidebar itself.

use std::time::Duration;

use dolf_render::LogoId;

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
    pub title: String,
    pub logo: LogoId,
    /// Last component of the folder the tab was started in.
    pub group: String,
    /// Time since the session last changed.
    pub age: Duration,
}
