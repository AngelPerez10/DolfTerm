//! A tab: a view, or a tree of panes with a session each.

use dolf_render::CellMetrics;
use dolf_session::SessionId;
use dolf_term::GridSize;
use dolf_ui::{MIN_COLS, MIN_ROWS, PaneId, PaneTree, SplitDir, grid_for};
use dolf_window::RectPx;

use super::SEPARATOR_PX;
use super::pane::{Pane, rect_size, whole_cell};
use crate::app::views::{NewSessionState, UsageState};

/// A tab's id: from 1, never reused. Not a [`SessionId`]: a tab exists before its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct TabId(pub(crate) u64);

/// One tab: a terminal (a tree of panes), or a view (New session, Agent usage) that runs
/// nothing.
#[derive(Debug)]
pub(crate) struct Tab {
    pub(crate) id: TabId,
    pub(crate) content: TabContent,
}

/// What a tab holds.
// At most `MAX_TABS` of them, each in its own `Tab`: a New session view inline costs nothing
// worth a box (a terminal's panes are on the heap already).
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub(crate) enum TabContent {
    Terminal(TerminalTab),
    NewSession(NewSessionState),
    // Boxed: its summary is much larger than the other variants.
    Usage(Box<UsageState>),
}

/// The panes of a terminal tab: the split tree, one [`Pane`] per leaf, and the focused one
/// (which gets the input and gives the tab its title, logo and bell).
#[derive(Debug)]
pub(crate) struct TerminalTab {
    pub(crate) tree: PaneTree,
    /// One per leaf of `tree`, in no particular order.
    pub(crate) panes: Vec<Pane>,
    /// Always a leaf of `tree`.
    pub(crate) focused: PaneId,
}

impl TerminalTab {
    pub(super) fn new(id: PaneId, grid: GridSize) -> TerminalTab {
        TerminalTab {
            tree: PaneTree::new(id),
            panes: vec![Pane::new(id, grid)],
            focused: id,
        }
    }

    pub(crate) fn focused_pane(&self) -> Option<&Pane> {
        self.pane(self.focused)
    }

    pub(crate) fn focused_pane_mut(&mut self) -> Option<&mut Pane> {
        self.pane_mut(self.focused)
    }

    pub(crate) fn pane(&self, id: PaneId) -> Option<&Pane> {
        self.panes.iter().find(|p| p.id == id)
    }

    pub(crate) fn pane_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        self.panes.iter_mut().find(|p| p.id == id)
    }

    /// Splits the focused pane 50/50, putting the pane `new` (no session yet) to its right or
    /// below it; the focus stays where it is. Refused, changing nothing, when the tab has
    /// `MAX_PANES` already or when either half of the focused pane, laid out in `area`, would
    /// hold fewer than [`MIN_COLS`] x [`MIN_ROWS`] cells of `cell` inside the padding `pad_px`.
    pub(crate) fn split(
        &mut self,
        new: PaneId,
        dir: SplitDir,
        area: RectPx,
        cell: CellMetrics,
        pad_px: f32,
    ) -> bool {
        let Some(grid) = self.focused_pane().map(|p| p.screen.grid()) else {
            return false;
        };
        // The tree checks whole cells without the padding; the padding is checked below.
        let mut tree = self.tree.clone();
        if !tree.split(self.focused, dir, new, area, whole_cell(cell)) {
            return false;
        }
        let fits = tree
            .layout(area, SEPARATOR_PX)
            .panes
            .iter()
            .filter(|(id, _)| *id == self.focused || *id == new)
            .all(|&(_, r)| {
                grid_for(rect_size(r), cell, pad_px)
                    .is_some_and(|g| g.cols >= MIN_COLS && g.rows >= MIN_ROWS)
            });
        if !fits {
            return false;
        }
        self.tree = tree;
        // The focused pane's grid until the next layout gives it its own.
        self.panes.push(Pane::new(new, grid));
        true
    }

    /// Removes the pane `pane`: its sibling takes its place in the tree and, if `pane` had the
    /// focus, the focus. Returns the removed pane; `None`, changing nothing, when `pane` is the
    /// only pane (closing it closes the tab) or not in this tab.
    pub(crate) fn remove(&mut self, pane: PaneId) -> Option<Pane> {
        let index = self.panes.iter().position(|p| p.id == pane)?;
        let sibling = self.tree.remove(pane)?;
        if self.focused == pane {
            self.focused = sibling;
        }
        Some(self.panes.swap_remove(index))
    }

    /// Places every pane in `area` (the client pixels of the tab's pane area).
    pub(crate) fn place(&mut self, area: RectPx) {
        for (id, rect) in self.tree.layout(area, SEPARATOR_PX).panes {
            if let Some(pane) = self.pane_mut(id) {
                pane.rect = rect;
                pane.usage_strip = None;
            }
        }
    }
}

impl Tab {
    pub(super) fn new(id: TabId, content: TabContent) -> Tab {
        Tab { id, content }
    }

    pub(crate) fn terminal(&self) -> Option<&TerminalTab> {
        match &self.content {
            TabContent::Terminal(t) => Some(t),
            _ => None,
        }
    }

    pub(crate) fn terminal_mut(&mut self) -> Option<&mut TerminalTab> {
        match &mut self.content {
            TabContent::Terminal(t) => Some(t),
            _ => None,
        }
    }

    /// The focused pane of a terminal tab.
    pub(crate) fn focused_pane(&self) -> Option<&Pane> {
        self.terminal().and_then(TerminalTab::focused_pane)
    }

    pub(crate) fn focused_pane_mut(&mut self) -> Option<&mut Pane> {
        self.terminal_mut().and_then(TerminalTab::focused_pane_mut)
    }

    /// The id of a terminal tab's focused pane.
    pub(crate) fn focused_pane_id(&self) -> Option<PaneId> {
        self.terminal().map(|t| t.focused)
    }

    /// The panes of a terminal tab (none for a view).
    pub(crate) fn panes(&self) -> &[Pane] {
        self.terminal().map_or(&[], |t| t.panes.as_slice())
    }

    /// The tab's title: its focused pane's (empty for a view, whose label is fixed).
    pub(crate) fn title(&self) -> &str {
        self.focused_pane().map_or("", |p| p.title.as_str())
    }

    /// The tab's bell mark: its focused pane's.
    pub(crate) fn bell(&self) -> bool {
        self.focused_pane().is_some_and(|p| p.bell)
    }

    pub(crate) fn new_session(&self) -> Option<&NewSessionState> {
        match &self.content {
            TabContent::NewSession(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn new_session_mut(&mut self) -> Option<&mut NewSessionState> {
        match &mut self.content {
            TabContent::NewSession(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn usage(&self) -> Option<&UsageState> {
        match &self.content {
            TabContent::Usage(s) => Some(s),
            _ => None,
        }
    }

    pub(crate) fn usage_mut(&mut self) -> Option<&mut UsageState> {
        match &mut self.content {
            TabContent::Usage(s) => Some(s),
            _ => None,
        }
    }

    /// The sessions of a terminal tab's panes, once started.
    pub(crate) fn sessions(&self) -> impl Iterator<Item = SessionId> + '_ {
        self.panes().iter().filter_map(|p| p.session)
    }

    pub(crate) fn is_terminal(&self) -> bool {
        matches!(self.content, TabContent::Terminal(_))
    }
}
