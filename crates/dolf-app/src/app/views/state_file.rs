//! What a view reads and saves off the UI thread: git branches and `state.toml`.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;

use dolf_config::state::State;
use dolf_window::Control;
use tracing::{debug, warn};

use super::new_session::{NewSessionState, acceptable_folder, detected_agents, is_drive_path};
use crate::app::tabs::{Tab, TabId};
use crate::app::{Shared, Terminal, lock, merge};

/// One branch read by a `dolf-git` thread.
#[derive(Debug)]
pub(crate) struct BranchRead {
    pub(crate) tab: TabId,
    /// The folder generation it was read for ([`NewSessionState::branch_gen`]).
    pub(crate) generation: u64,
    pub(crate) branch: Option<String>,
}

/// Starts the single `dolf-state` writer: it saves every snapshot it receives to `path`, in
/// order, skipping to the newest when several are queued, so an older snapshot never overwrites
/// a newer one. It ends when the sender is dropped (the window closed), and is joined by
/// `Shared::shutdown`, so the last save completes. A failure is logged by its code only.
fn spawn_state_writer(shared: &Shared, path: PathBuf) -> Option<Sender<State>> {
    let (tx, rx) = mpsc::channel::<State>();
    let writer = thread::Builder::new()
        .name("dolf-state".into())
        .spawn(move || {
            while let Ok(mut state) = rx.recv() {
                while let Ok(newer) = rx.try_recv() {
                    state = newer;
                }
                match state.save(&path) {
                    Ok(()) => debug!("state saved"),
                    Err(err) => warn!(
                        code = err.raw_os_error(),
                        kind = ?err.kind(),
                        "state not saved"
                    ),
                }
            }
        });
    match writer {
        Ok(handle) => {
            shared.keep(handle);
            Some(tx)
        }
        Err(err) => {
            warn!(code = err.raw_os_error(), "state writer not started");
            None
        }
    }
}

impl Terminal {
    /// Reads the branch of the New session tab `id`'s folder on a detached `dolf-git` thread
    /// (S23), which hands it to the UI through `Shared::branches`. Only a drive-letter folder is
    /// read; the thread is never joined (a slow disk cannot hold up closing the window).
    pub(in crate::app) fn read_branch(&self, id: TabId) {
        let Some(view) = self.tabs.get(id).and_then(Tab::new_session) else {
            return;
        };
        if !is_drive_path(&view.folder) {
            return;
        }
        let (folder, generation) = (view.folder.clone(), view.branch_gen);
        let shared = Arc::clone(&self.shared);
        let waker = self.waker.clone();
        let reader = thread::Builder::new()
            .name("dolf-git".into())
            .spawn(move || {
                let branch = dolf_platform::git::branch_of(&folder);
                lock(&shared.branches).push_back(BranchRead {
                    tab: id,
                    generation,
                    branch,
                });
                waker.wake();
            });
        if let Err(err) = reader {
            debug!(code = err.raw_os_error(), "branch reader not started");
        }
    }

    /// The branches the `dolf-git` threads read: each goes to its tab if it is still a New
    /// session tab on the same folder.
    pub(in crate::app) fn on_branches(&mut self) -> Control {
        let reads = std::mem::take(&mut *lock(&self.shared.branches));
        let active = self.tabs.active().map(|tab| tab.id);
        let mut control = Control::Idle;
        for read in reads {
            let Some(view) = self.tabs.by_id(read.tab).and_then(Tab::new_session_mut) else {
                continue;
            };
            if view.branch_gen != read.generation || view.branch == read.branch {
                continue;
            }
            view.branch = read.branch;
            if active == Some(read.tab) {
                control = merge(control, self.redraw());
            }
        }
        control
    }

    /// Saves the folder (if valid) and the agent (if detected) of `view` in `state.toml`, off
    /// the UI thread. Nothing of it is logged.
    pub(in crate::app) fn remember(&mut self, view: &NewSessionState) {
        if acceptable_folder(&view.folder) {
            self.state.remember_folder(view.folder.clone());
        }
        let detected = &self.chrome.agents;
        if let Some((_, name, _)) = view
            .selected_agent
            .and_then(|chosen| detected_agents(detected).find(|(i, _, _)| *i == chosen))
        {
            self.state.last_agent = Some(name.to_owned());
        }
        let Some(path) = &self.state_path else {
            return;
        };
        if self.state_tx.is_none() {
            self.state_tx = spawn_state_writer(&self.shared, path.clone());
        }
        if let Some(tx) = &self.state_tx
            && tx.send(self.state.clone()).is_err()
        {
            warn!("state writer gone; state not saved");
            self.state_tx = None;
        }
    }
}
