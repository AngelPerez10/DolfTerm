//! Opening terminals from the UI thread, and placing each session when it is ready.

use std::path::PathBuf;
use std::time::Instant;

use dolf_session::SessionState;
use dolf_term::GridSize;
use dolf_ui::{PaneId, grid_for, padding_px};
use dolf_window::{Control, Window};
use tracing::{debug, info, warn};

use super::list::{MAX_TABS, Tabs};
use super::starter::{Launched, Start, spawn_starter};
use super::tab::{Tab, TabContent, TabId};
use super::unread::Unread;
use crate::agent_cli::AgentStart;
use crate::app::views::{self, NewSessionState};
use crate::app::{Fatal, StartError, Terminal, with_session};

/// What a starter's result for a pane leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StartOutcome {
    /// The pane gets its running session.
    Attach,
    /// The pane (or its tab) was closed before: only its session, if one started, is closed.
    Orphan,
    /// The pane is closed (with its tab, if it is the tab's last): its shell already ended, or
    /// could not start while other panes remain (or the window is closing).
    CloseTab,
    /// The only pane of the only tab could not start its shell: the app ends and reports it.
    Fatal,
}

/// The outcome for `pane` of a start that failed (`exited` is `None`) or started a session that
/// has (`Some(true)`) or has not (`Some(false)`) ended already.
pub(super) fn start_outcome(
    tabs: &Tabs,
    pane: PaneId,
    closing: bool,
    exited: Option<bool>,
) -> StartOutcome {
    let Some(tab) = tabs.tab_of(pane) else {
        return StartOutcome::Orphan;
    };
    let only = tabs.len() == 1 && tabs.get(tab).is_some_and(|t| t.panes().len() == 1);
    match exited {
        // While the window closes, a starter that lost the race with the closer fails with
        // `Closed`: that is no failure to report.
        None if only && !closing => StartOutcome::Fatal,
        None | Some(true) => StartOutcome::CloseTab,
        Some(false) => StartOutcome::Attach,
    }
}

impl Terminal {
    /// The grid a new terminal tab starts with: the whole pane area's from the cell metrics,
    /// else the focused pane's, else the first tab's.
    fn new_tab_grid(&self) -> GridSize {
        let full = self
            .metrics()
            .and_then(|cell| grid_for(self.chrome.terminal_size(), cell, padding_px(self.dpi)));
        full.or_else(|| self.tabs.focused_pane().map(|pane| pane.screen.grid()))
            .unwrap_or(self.spawn_grid)
    }

    /// `NewTab` (`+`, `Ctrl+Shift+T` and the sidebar's New session, E9): opens the New session
    /// view at the end and activates it; its branch is read on a thread of its own. With
    /// [`MAX_TABS`] open it does nothing.
    pub(in crate::app) fn open_new_session(&mut self, window: &Window) -> Control {
        let folder = self.first_folder();
        self.open_new_session_in(window, folder)
    }

    /// The folder button of the sidebar: the picker (modal, S22) and New session in what it
    /// gives. Nothing is opened if the user cancels it. The path is never logged.
    pub(in crate::app) fn open_session_in_folder(&mut self, window: &Window) -> Control {
        if self.tabs.len() >= MAX_TABS {
            // What the user picked would go nowhere.
            return Control::Idle;
        }
        let current = self.first_folder();
        let initial = views::is_drive_path(&current).then_some(current.as_path());
        match self.host.pick_folder(window, initial) {
            Some(folder) if views::acceptable_folder(&folder) => {
                self.open_new_session_in(window, folder)
            }
            picked => {
                if picked.is_some() {
                    debug!("picked folder refused: not a valid drive-letter folder");
                }
                self.pending_frame()
            }
        }
    }

    /// The folder a New session starts in.
    fn first_folder(&self) -> PathBuf {
        // Without the file system: a check on the UI thread could block on a network path. The
        // shell's start checks the folder again (`shell::launch_directory`).
        let configured = self.config.starting_directory.clone();
        views::initial_folder(&self.tabs, self.last_shell_tab, || {
            configured.or_else(dolf_platform::paths::home_dir)
        })
    }

    fn open_new_session_in(&mut self, window: &Window, folder: PathBuf) -> Control {
        let mut view = NewSessionState::new(folder);
        view.selected_agent = views::agent_index(self.state.last_agent.as_deref());
        let Some(id) = self.tabs.new_view(TabContent::NewSession(view)) else {
            debug!(
                max = MAX_TABS,
                "new session ignored: the tab limit is reached"
            );
            return Control::Idle;
        };
        self.read_branch(id);
        info!(
            tab = id.0,
            tabs = self.tabs.len(),
            "new session view opened"
        );
        match self.tabs.index_of(id) {
            Some(index) => self.show_tab(window, index),
            None => Control::Idle,
        }
    }

    /// Turns the New session tab `id` into a terminal tab in the same place, with the shell in the
    /// folder (or the fallback, if it is gone by then) or, if given, with `agent` at work in that
    /// folder and no other: if it cannot be, the view comes back (see `refused`). The folder and
    /// the agent are saved in `state.toml` (off the UI thread). Nothing is typed into the shell.
    pub(in crate::app) fn open_terminal_from(
        &mut self,
        window: &Window,
        id: TabId,
        agent: Option<AgentStart>,
    ) -> Control {
        if self.tabs.get(id).and_then(Tab::new_session).is_none() {
            return Control::Idle;
        }
        let grid = self.new_tab_grid();
        let Some(TabContent::NewSession(view)) = self.tabs.make_terminal(id, grid) else {
            return Control::Idle;
        };
        let Some(pane) = self.tabs.get(id).and_then(Tab::focused_pane_id) else {
            return Control::Idle;
        };
        self.remember(&view, agent.as_ref().map(|start| start.agent));
        let cwd = views::acceptable_folder(&view.folder).then(|| view.folder.clone());
        let with_agent = agent.is_some();
        if with_agent && let Some(pane) = self.tabs.pane_mut(id, pane) {
            if let Some(start) = &agent
                && !start.prompt.trim().is_empty()
            {
                pane.agent.launched_prompt(start.agent);
            }
            pane.asked = Some(Box::new(view));
            pane.unread = Some(Unread::new(Instant::now()));
        }
        let started = spawn_starter(
            &self.shared,
            &self.waker,
            &self.config,
            self.session_config.clone(),
            pane,
            grid,
            Start { cwd, agent },
        );
        if let Err(err) = started {
            warn!(error = %err, "terminal not opened");
            let back = self.take_back(window, pane, &StartError::NoThread);
            return back.unwrap_or_else(|| self.remove_tab(window, id));
        }
        info!(
            tab = id.0,
            tabs = self.tabs.len(),
            with_agent,
            "terminal opened from new session"
        );
        if self.tabs.active().is_some_and(|tab| tab.id == id) {
            // The pane is a terminal's now: the grid, the text cursor area and the title.
            return self.enter_active(window);
        }
        self.relayout(window, self.client);
        self.redraw()
    }

    /// A starter thread delivered `result` for the pane `pane`.
    pub(in crate::app) fn on_started(
        &mut self,
        window: &Window,
        pane: PaneId,
        result: Result<Launched, StartError>,
    ) -> Control {
        if let Err(err) = &result
            && let Some(control) = self.take_back(window, pane, err)
        {
            return control;
        }
        // Whether the session already ended: its `Exited` came before this result, when no pane
        // had the session, and was dropped. A session the manager no longer holds counts too.
        let exited = result.as_ref().ok().map(|launched| {
            with_session(&self.shared, Some(launched.session), |s| {
                matches!(s.state(), SessionState::Exited(_))
            })
            .unwrap_or(true)
        });
        let outcome = start_outcome(&self.tabs, pane, self.closing, exited);
        let (launched, tab) = match (outcome, result, self.tabs.tab_of(pane)) {
            (StartOutcome::Attach, Ok(launched), Some(tab)) => (launched, tab),
            (StartOutcome::Fatal, Err(err), _) => {
                self.fatal = Some(Fatal::Start(err));
                return Control::Exit;
            }
            (StartOutcome::CloseTab, Ok(launched), Some(tab)) => {
                info!(
                    tab = tab.0,
                    pane = pane.0,
                    session = launched.session.0,
                    "shell ended before its pane attached; pane closed"
                );
                self.close_session(launched.session);
                // Only the pane, unless it is its tab's last.
                return self.close_pane(window, tab, pane);
            }
            (StartOutcome::CloseTab, Err(err), Some(tab)) => {
                warn!(tab = tab.0, pane = pane.0, error = %err, "pane shell not started; pane closed");
                return self.close_pane(window, tab, pane);
            }
            (_, Ok(launched), _) => {
                // The pane (or its tab) was closed before its shell started: only the session
                // is closed, every other pane is untouched.
                debug!(
                    pane = pane.0,
                    session = launched.session.0,
                    "shell of a closed pane closed"
                );
                self.close_session(launched.session);
                return Control::Idle;
            }
            // A closed pane whose start failed; the other combinations do not occur.
            (_, Err(_), _) => return Control::Idle,
        };
        let id = launched.session;
        let shared = &self.shared;
        let Some(p) = self.tabs.pane_mut(tab, pane) else {
            // Only a terminal tab's pane starts a shell; never reached, but a session is never
            // left running without a pane.
            self.close_session(id);
            return Control::Idle;
        };
        debug!(
            tab = tab.0,
            pane = pane.0,
            session = id.0,
            "session started"
        );
        p.session = Some(id);
        p.shell_name = launched.shell_name;
        p.folder = launched.folder;
        p.cwd = launched.cwd;
        let grid = p.screen.grid();
        if grid != p.spawn_grid
            && let Some(Err(err)) = with_session(shared, Some(id), |s| s.resize(grid))
        {
            debug!(error = %err, "session resize not applied");
        }
        p.asked = None;
        for key in std::mem::take(&mut p.pending_keys) {
            if !matches!(
                with_session(shared, Some(id), |s| s.send_key(&key)),
                Some(Ok(()))
            ) {
                debug!("early keys dropped");
                break;
            }
        }
        // Its first events may have come before this result, when no pane had the session.
        let pid = with_session(shared, Some(id), |s| {
            p.catch_up(s, Instant::now());
            s.pid()
        });
        // An agent that already said all it had to say sends no event that asks who runs there.
        if let Some(pid) = pid {
            self.procs.request(pane, pid);
        }
        if self.tabs.active().is_some_and(|t| t.id == tab) {
            return self.enter_active(window);
        }
        // Its tab and sidebar row show the shell's name and folder now.
        self.redraw()
    }
}
