//! A tab: a view, or a tree of panes with a session each.

use dolf_render::CellMetrics;
use dolf_session::SessionId;
use dolf_term::GridSize;
use dolf_ui::{MAX_PANES, NoSplit, PaneId, PaneLayout, PaneTree, SplitDir};
use dolf_window::RectPx;

use super::SEPARATOR_PX;
use super::pane::Pane;
use super::place::{has_room, split_header, whole_cell};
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
    /// The focused pane has the whole tab, over the others, which go on behind it (E17). Never
    /// with a single pane.
    maximized: bool,
}

impl TerminalTab {
    pub(super) fn new(id: PaneId, grid: GridSize) -> TerminalTab {
        TerminalTab {
            tree: PaneTree::new(id),
            panes: vec![Pane::new(id, grid)],
            focused: id,
            maximized: false,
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

    /// The tree with `target` split 50/50 and the pane `new` to its right or below it, or why it
    /// can not be: the tab has `MAX_PANES` already, or either half, laid out in `area`, would have
    /// less than the least a pane may (see [`has_room`]).
    fn split_tree(
        &self,
        (target, new): (PaneId, PaneId),
        dir: SplitDir,
        area: RectPx,
        cell: CellMetrics,
        dpi: u32,
    ) -> Result<PaneTree, NoSplit> {
        if self.tree.len() >= MAX_PANES {
            return Err(NoSplit::PaneLimit);
        }
        let mut tree = self.tree.clone();
        if !tree.split(target, dir, new, area, whole_cell(cell)) {
            return Err(NoSplit::NoRoom);
        }
        let panes = tree.layout(area, SEPARATOR_PX).panes;
        let mut halves = panes.iter().filter(|(id, _)| *id == target || *id == new);
        if halves.all(|&(_, leaf)| has_room(leaf, cell, dpi)) {
            Ok(tree)
        } else {
            Err(NoSplit::NoRoom)
        }
    }

    /// Why the pane `target` can not be split, if it can not.
    pub(crate) fn no_split(
        &self,
        target: PaneId,
        dir: SplitDir,
        area: RectPx,
        cell: CellMetrics,
        dpi: u32,
    ) -> Option<NoSplit> {
        // No pane has this id: they start from 1.
        let halves = (target, PaneId(0));
        self.split_tree(halves, dir, area, cell, dpi).err()
    }

    /// Splits `target` 50/50, putting the pane `new` (no session yet) to its right or below it;
    /// the focus stays where it is, and every pane is seen again. Refused, changing nothing, when
    /// [`TerminalTab::no_split`] says why.
    pub(crate) fn split(
        &mut self,
        (target, new): (PaneId, PaneId),
        dir: SplitDir,
        area: RectPx,
        cell: CellMetrics,
        dpi: u32,
    ) -> Result<(), NoSplit> {
        let tree = self.split_tree((target, new), dir, area, cell, dpi)?;
        let grid = self.pane(target).ok_or(NoSplit::NoRoom)?.screen.grid();
        self.tree = tree;
        self.maximized = false;
        // The grid of the pane it comes from, until the next layout gives it its own.
        self.panes.push(Pane::new(new, grid));
        Ok(())
    }

    /// Removes the pane `pane`: its sibling takes its place in the tree and, if `pane` had the
    /// focus, the focus. Returns the removed pane; `None`, changing nothing, when `pane` is the
    /// only pane (closing it closes the tab) or not in this tab.
    pub(crate) fn remove(&mut self, pane: PaneId) -> Option<Pane> {
        let index = self.panes.iter().position(|p| p.id == pane)?;
        let sibling = self.tree.remove(pane)?;
        if self.focused == pane {
            self.focus(sibling);
        }
        let removed = self.panes.swap_remove(index);
        self.maximized &= self.panes.len() > 1;
        Some(removed)
    }

    /// Gives the focus to the pane `pane`; `false` if it is not in this tab. A maximized pane that
    /// loses it is no longer maximized.
    pub(crate) fn focus(&mut self, pane: PaneId) -> bool {
        let there = self.tree.contains(pane);
        if there && self.focused != pane {
            self.focused = pane;
            self.maximized = false;
        }
        there
    }

    pub(crate) fn is_maximized(&self) -> bool {
        self.maximized
    }

    /// Maximizes the focused pane over the others, if there are, or restores it.
    pub(crate) fn set_maximized(&mut self, maximized: bool) {
        self.maximized = maximized && self.panes.len() > 1;
    }

    /// Whether the pane `pane` is seen while this tab is.
    pub(crate) fn is_visible(&self, pane: PaneId) -> bool {
        !self.maximized || self.focused == pane
    }

    /// The panes that are seen while this tab is, in reading order.
    pub(crate) fn visible(&self) -> impl Iterator<Item = &Pane> {
        let leaves = self.tree.leaves().into_iter();
        leaves
            .filter(|&id| self.is_visible(id))
            .filter_map(|id| self.pane(id))
    }

    /// What is seen in `area`: every pane and separator, or only the maximized pane.
    pub(crate) fn layout(&self, area: RectPx) -> PaneLayout {
        if self.maximized {
            PaneLayout {
                panes: vec![(self.focused, area)],
                separators: Vec::new(),
            }
        } else {
            self.tree.layout(area, SEPARATOR_PX)
        }
    }

    /// Places the panes that are seen in `area` (the client pixels of the tab's pane area). The
    /// others keep the place, and so the size, they had.
    pub(crate) fn place(&mut self, area: RectPx, dpi: u32) {
        for (id, leaf) in self.layout(area).panes {
            if let Some(pane) = self.pane_mut(id) {
                (pane.header, pane.rect) = split_header(leaf, dpi);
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
