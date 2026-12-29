//! The open tabs and which one is active.

use dolf_session::SessionId;
use dolf_term::GridSize;
use dolf_ui::PaneId;

use super::pane::Pane;
use super::tab::{Tab, TabContent, TabId, TerminalTab};
use crate::app::agents::Activity;

/// Most tabs open at once (S19). One more `NewTab` does nothing.
pub(crate) const MAX_TABS: usize = 32;

/// The tabs in display order, with the index of the active one.
#[derive(Debug, Default)]
pub(crate) struct Tabs {
    list: Vec<Tab>,
    active: usize,
    /// The id the next tab gets.
    next_id: u64,
    /// The id the next pane gets: from 1, never reused (across every tab).
    next_pane: u64,
}

impl Tabs {
    /// Adds a terminal tab with one pane at the end (not activated) and returns its id; `None`
    /// when [`MAX_TABS`] are open.
    pub(crate) fn new_tab(&mut self, grid: GridSize) -> Option<TabId> {
        if self.list.len() >= MAX_TABS {
            return None;
        }
        let pane = self.next_pane_id();
        self.push(TabContent::Terminal(TerminalTab::new(pane, grid)))
    }

    /// Adds a view tab at the end (not activated); `None` when [`MAX_TABS`] are open.
    pub(crate) fn new_view(&mut self, content: TabContent) -> Option<TabId> {
        self.push(content)
    }

    /// A pane id never given before (a refused split just leaves one unused).
    pub(crate) fn next_pane_id(&mut self) -> PaneId {
        self.next_pane += 1;
        PaneId(self.next_pane)
    }

    fn push(&mut self, content: TabContent) -> Option<TabId> {
        if self.list.len() >= MAX_TABS {
            return None;
        }
        self.next_id += 1;
        let id = TabId(self.next_id);
        self.list.push(Tab::new(id, content));
        Some(id)
    }

    /// Turns the tab `id` into a terminal tab with one pane of `grid`, in the same place and
    /// with the same id (Open terminal in New session). Returns what it held; `None` if there
    /// is no such tab.
    pub(crate) fn make_terminal(&mut self, id: TabId, grid: GridSize) -> Option<TabContent> {
        self.index_of(id)?;
        let pane = self.next_pane_id();
        let tab = self.by_id(id)?;
        Some(std::mem::replace(
            &mut tab.content,
            TabContent::Terminal(TerminalTab::new(pane, grid)),
        ))
    }

    /// Removes the tab `id` and returns the sessions of all its panes. When it was active, the
    /// tab to its right becomes active, or the one to its left if it was the last.
    pub(crate) fn close(&mut self, id: TabId) -> Vec<SessionId> {
        let Some(index) = self.index_of(id) else {
            return Vec::new();
        };
        let tab = self.list.remove(index);
        if index < self.active || self.active >= self.list.len() {
            self.active = self.active.saturating_sub(1);
        }
        tab.sessions().collect()
    }

    pub(crate) fn active(&self) -> Option<&Tab> {
        self.list.get(self.active)
    }

    pub(crate) fn active_mut(&mut self) -> Option<&mut Tab> {
        self.list.get_mut(self.active)
    }

    /// The focused pane of the active tab; `None` when the active tab is a view.
    pub(crate) fn focused_pane(&self) -> Option<&Pane> {
        self.active().and_then(Tab::focused_pane)
    }

    pub(crate) fn focused_pane_mut(&mut self) -> Option<&mut Pane> {
        self.active_mut().and_then(Tab::focused_pane_mut)
    }

    /// The client pixel of the active tab's focused pane's corner while that pane composes:
    /// where its IME windows are measured from.
    pub(crate) fn composing_origin(&self) -> Option<(i32, i32)> {
        self.focused_pane()
            .filter(|p| p.composition.is_some())
            .map(|p| (p.rect.x, p.rect.y))
    }

    pub(crate) fn active_index(&self) -> usize {
        self.active
    }

    /// Makes the tab at `index` active; `false` if there is none.
    pub(crate) fn activate(&mut self, index: usize) -> bool {
        if index >= self.list.len() {
            return false;
        }
        self.active = index;
        true
    }

    /// Takes the tab `id` to `index`, or to the end if there are fewer; the active tab is still
    /// the same one. `false` if it is there already, or if there is no such tab.
    pub(crate) fn move_tab(&mut self, id: TabId, index: usize) -> bool {
        let Some(from) = self.index_of(id) else {
            return false;
        };
        let active = self.active().map(|tab| tab.id);
        let tab = self.list.remove(from);
        let to = index.min(self.list.len());
        self.list.insert(to, tab);
        self.active = active.and_then(|id| self.index_of(id)).unwrap_or(0);
        from != to
    }

    /// Focuses the pane `pane` of the terminal tab at `index`; `false` if it has no such pane.
    pub(crate) fn focus(&mut self, index: usize, pane: PaneId) -> bool {
        match self.list.get_mut(index).and_then(Tab::terminal_mut) {
            Some(term) => term.focus(pane),
            None => false,
        }
    }

    /// The Agent usage tab, if it is open.
    pub(crate) fn usage_tab_mut(&mut self) -> Option<&mut Tab> {
        self.list.iter_mut().find(|tab| tab.usage().is_some())
    }

    /// Activates the next tab, wrapping to the first.
    pub(crate) fn next(&mut self) {
        if !self.list.is_empty() {
            self.active = (self.active + 1) % self.list.len();
        }
    }

    /// Activates the previous tab, wrapping to the last.
    pub(crate) fn prev(&mut self) {
        if !self.list.is_empty() {
            self.active = (self.active + self.list.len() - 1) % self.list.len();
        }
    }

    /// The tab and pane whose session is `session`.
    pub(crate) fn by_session(&self, session: SessionId) -> Option<(TabId, PaneId)> {
        self.list.iter().find_map(|t| {
            t.panes()
                .iter()
                .find(|p| p.session == Some(session))
                .map(|p| (t.id, p.id))
        })
    }

    /// The terminal tab that holds the pane `pane`.
    pub(crate) fn tab_of(&self, pane: PaneId) -> Option<TabId> {
        self.list
            .iter()
            .find(|t| t.panes().iter().any(|p| p.id == pane))
            .map(|t| t.id)
    }

    /// The pane `pane` of the tab `tab`.
    pub(crate) fn pane_mut(&mut self, tab: TabId, pane: PaneId) -> Option<&mut Pane> {
        self.by_id(tab)?.terminal_mut()?.pane_mut(pane)
    }

    pub(crate) fn by_id(&mut self, id: TabId) -> Option<&mut Tab> {
        self.list.iter_mut().find(|t| t.id == id)
    }

    pub(crate) fn get(&self, id: TabId) -> Option<&Tab> {
        self.list.iter().find(|t| t.id == id)
    }

    pub(crate) fn index_of(&self, id: TabId) -> Option<usize> {
        self.list.iter().position(|t| t.id == id)
    }

    pub(crate) fn len(&self) -> usize {
        self.list.len()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Tab> {
        self.list.iter()
    }

    /// Every pane of every terminal tab.
    pub(crate) fn panes(&self) -> impl Iterator<Item = &Pane> {
        self.list.iter().flat_map(Tab::panes)
    }

    /// The panes that are seen, the one with the focus first.
    pub(crate) fn seen(&self) -> impl Iterator<Item = &Pane> {
        let term = self.active().and_then(Tab::terminal).into_iter();
        term.flat_map(|term| {
            let others = term.visible().filter(move |pane| pane.id != term.focused);
            term.focused_pane().into_iter().chain(others)
        })
    }

    /// Whether the pane `pane` of the tab `tab` is one of those.
    pub(crate) fn is_seen(&self, tab: TabId, pane: PaneId) -> bool {
        let active = self.active().filter(|active| active.id == tab);
        let term = active.and_then(Tab::terminal);
        term.is_some_and(|term| term.is_visible(pane))
    }

    /// The panes whose agent is at work.
    pub(crate) fn working(&self) -> Vec<PaneId> {
        let working = |pane: &&Pane| pane.agent.activity() == Activity::Working;
        self.panes().filter(working).map(|pane| pane.id).collect()
    }

    /// Whether the agent of one of those that were `working` ended its turn, or is gone. Another
    /// one may have started meanwhile, so counting them would not tell.
    pub(crate) fn ended_turn(&self, working: &[PaneId]) -> bool {
        let still = if working.is_empty() {
            Vec::new()
        } else {
            self.working()
        };
        working.iter().any(|pane| !still.contains(pane))
    }

    /// Every terminal tab's panes, with the tab's id.
    pub(crate) fn terminals_mut(&mut self) -> impl Iterator<Item = (TabId, &mut TerminalTab)> {
        self.list.iter_mut().filter_map(|t| {
            let id = t.id;
            t.terminal_mut().map(|term| (id, term))
        })
    }

    /// Every pane of every terminal tab, with its tab's id.
    pub(crate) fn panes_mut(&mut self) -> impl Iterator<Item = (TabId, &mut Pane)> {
        self.list.iter_mut().flat_map(|t| {
            let id = t.id;
            let panes: &mut [Pane] = match &mut t.content {
                TabContent::Terminal(term) => &mut term.panes,
                _ => &mut [],
            };
            panes.iter_mut().map(move |p| (id, p))
        })
    }
}
