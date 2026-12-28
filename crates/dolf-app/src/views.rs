//! The view tabs of the window (3.4): New session, and Agent usage (Task 9). A view runs
//! nothing: its keys and its pointer never reach a session.
//!
//! New session shows a folder (where Open terminal starts the shell), its git branch, a prompt
//! that is not editable yet (E8) and the agent picker:
//! - the folder comes from the last active terminal tab, else the configuration, else the
//!   profile; the picker (only from a focused click, S20/S22) gives one that is validated as a
//!   `starting_directory` and must be on a drive letter before it is used;
//! - the branch is read from `.git/HEAD` (S23) on a detached `dolf-git` thread, only for a
//!   drive-letter folder (never a UNC or device path); a result for a closed tab or an older
//!   folder is dropped;
//! - Open terminal (or Enter) saves the folder and the agent in `state.toml` on the single
//!   `dolf-state` writer thread and turns the tab into a terminal tab in the folder.
//!
//! Agent usage (spec §6.5) is the one tab the title bar's chart icon opens or activates. It shows
//! what [`super::usage`] reads; only a debug build launched with `--dev-usage-fixture` shows the
//! sample data instead (S24). Its summary is computed when the data, the range or the agent
//! filter change, never on a hover, a scroll or a frame.
//!
//! Every view action goes through the focus gate of S20. Folder paths, branches and agent names
//! (and every name and number of the usage data) are drawn, never logged (D24).

use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;

use dolf_config::state::State;
use dolf_config::validate_starting_directory;
use dolf_render::{LogoId, RectF};
use dolf_ui::views::usage::{
    Range, UsageData, UsageHit, UsageLayout, UsageSource, UsageSummary, UsageViewState,
    clamp_scroll, view_summary,
};
use dolf_ui::{AGENTS, NewSessionHit, NewSessionLayout, NewSessionModel};
use dolf_window::{
    Control, KeyInput, MouseButton, WheelLines, Window, WindowEvent, wheel_scroll_lines,
};
use tracing::{debug, info, warn};

use super::tabs::{Pane, Tab, TabContent, TabId, Tabs};
use super::{Shared, Terminal, lock, merge};
use crate::host::chrome_click_accepted;

/// `VK_RETURN`, `VK_ESCAPE` and `VK_F5`.
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;
const VK_F5: u16 = 0x74;

/// The label of a New session tab, in the title bar and the window title.
pub(crate) const NEW_SESSION_TITLE: &str = "New session";
/// The label of the Agent usage tab.
pub(crate) const USAGE_TITLE: &str = "Agent usage";

/// The state of a New session tab.
#[derive(Debug)]
pub(crate) struct NewSessionState {
    /// Where Open terminal starts the shell; empty when no folder was found. Never logged.
    pub(crate) folder: PathBuf,
    /// The folder's git branch, once the `dolf-git` thread read it. Never logged.
    pub(crate) branch: Option<String>,
    /// Bumped on every folder change: a branch read for an older folder is dropped.
    pub(crate) branch_gen: u64,
    /// The chosen agent, by index into `AGENTS`; shown only while it is detected.
    pub(crate) selected_agent: Option<usize>,
    pub(crate) menu_open: bool,
    pub(crate) hover: Option<NewSessionHit>,
    pub(crate) pressed: Option<NewSessionHit>,
    /// The layout and model of the last frame (DIPs), to hit-test what is on screen; `None`
    /// before the first frame. The layout needs a canvas to measure text, so it is computed
    /// while drawing.
    pub(crate) drawn: Option<(NewSessionLayout, NewSessionModel)>,
}

/// DIPs one wheel line scrolls Agent usage.
const USAGE_LINE_DIP: f32 = 20.0;
/// `WHEEL_DELTA`: one notch of the wheel.
const WHEEL_NOTCH: f32 = 120.0;

/// The state of the Agent usage tab: its data, what the view shows besides it, and the summary
/// drawn, kept until the data, the range or the agent filter change.
#[derive(Debug)]
pub(crate) struct UsageState {
    pub(crate) data: UsageData,
    pub(crate) view: UsageViewState,
    /// `view_summary(&data, &view)`, computed again only when one of the two changes.
    pub(crate) summary: UsageSummary,
    /// How many times the summary was computed (a count, for the log and the tests).
    pub(crate) summaries: u64,
}

/// A click on Agent usage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UsageAction {
    Range(Range),
    /// Filter by this agent (index into `UsageData::agents`), or clear the filter if it is the
    /// one already chosen.
    Agent(usize),
    /// "esc": close the tab.
    Close,
}

fn usage_action(hit: UsageHit) -> Option<UsageAction> {
    match hit {
        UsageHit::Range(range) => Some(UsageAction::Range(range)),
        UsageHit::Agent(i) => Some(UsageAction::Agent(i)),
        UsageHit::Esc => Some(UsageAction::Close),
        // A model row only shows its tooltip.
        UsageHit::Model(_) => None,
    }
}

impl UsageState {
    /// The view of `data` over the last 7 days, unfiltered; with no records, the empty state.
    pub(crate) fn new(data: UsageData, source: UsageSource) -> UsageState {
        let view = UsageViewState {
            range: Range::Days7,
            agent: None,
            hover: None,
            pressed: None,
            scroll: 0.0,
            empty: data.records.is_empty(),
            source,
        };
        UsageState {
            summary: view_summary(&data, &view),
            data,
            view,
            summaries: 1,
        }
    }

    /// Shows `data` instead, with the same range, filter and scroll. A reading that failed
    /// (`UsageSource::Failed`) leaves the data there was.
    pub(crate) fn set_data(&mut self, data: UsageData, source: UsageSource) {
        if source == UsageSource::Failed && !self.view.empty {
            return;
        }
        self.view.source = source;
        self.view.empty = data.records.is_empty();
        self.data = data;
        // They are indexes into the old data.
        self.forget_pointer();
        self.summarise();
    }

    /// Computes the summary again (after a change of data, range or filter).
    fn summarise(&mut self) {
        self.summary = view_summary(&self.data, &self.view);
        self.summaries += 1;
        debug!(count = self.summaries, "usage summary computed");
    }

    /// The layout in `pane` (DIPs), with the scroll first clamped to the content (a resize or a
    /// filter may have shortened it).
    pub(crate) fn layout(&mut self, pane: RectF) -> UsageLayout {
        let lay = UsageLayout::compute(pane, &self.summary, &self.view);
        let scroll = clamp_scroll(self.view.scroll, lay.content_h, pane.h);
        if scroll.to_bits() == self.view.scroll.to_bits() {
            return lay;
        }
        self.view.scroll = scroll;
        UsageLayout::compute(pane, &self.summary, &self.view)
    }

    /// The pointer moved over `hit`; `true` if the hover changed (a model's tooltip shows).
    pub(crate) fn on_move(&mut self, hit: Option<UsageHit>) -> bool {
        std::mem::replace(&mut self.view.hover, hit) != hit
    }

    /// The left button went down on `hit`; `true` if what is shown changed.
    pub(crate) fn on_down(&mut self, hit: Option<UsageHit>) -> bool {
        let pressed = hit.filter(|h| usage_action(*h).is_some());
        std::mem::replace(&mut self.view.pressed, pressed) != pressed
    }

    /// The left button went up on `hit`: whether what is shown changed, and the click's action
    /// when it is released over the element it was pressed on.
    pub(crate) fn on_up(&mut self, hit: Option<UsageHit>) -> (bool, Option<UsageAction>) {
        let Some(pressed) = self.view.pressed.take() else {
            return (false, None);
        };
        let action = (hit == Some(pressed))
            .then(|| usage_action(pressed))
            .flatten();
        (true, action)
    }

    /// Carries out a range or agent click; `true` if the view changed. `Close` is the owner's.
    pub(crate) fn apply(&mut self, action: UsageAction) -> bool {
        match action {
            UsageAction::Range(range) if range != self.view.range => self.view.range = range,
            UsageAction::Agent(i) if i < self.data.agents.len() => {
                self.view.agent = if self.view.agent == Some(i) {
                    None
                } else {
                    Some(i)
                };
            }
            UsageAction::Range(_) | UsageAction::Agent(_) | UsageAction::Close => return false,
        }
        self.summarise();
        true
    }

    /// The wheel turned by `delta` over the view in `pane`: `lines` lines of 20 DIP per notch
    /// (a page for `WheelLines::Page`), in proportion to the delta, so the partial notches of a
    /// high-resolution wheel add up. `true` if the scroll changed.
    pub(crate) fn on_wheel(&mut self, delta: i16, lines: WheelLines, pane: RectF) -> bool {
        let per_notch = match lines {
            WheelLines::Lines(n) => {
                #[allow(clippy::cast_precision_loss)]
                let n = n.min(1000) as f32;
                n * USAGE_LINE_DIP
            }
            WheelLines::Page => pane.h.max(0.0),
        };
        let before = self.view.scroll;
        // Up (a positive delta) scrolls towards the top.
        self.view.scroll -= f32::from(delta) / WHEEL_NOTCH * per_notch;
        let _ = self.layout(pane);
        self.view.scroll.to_bits() != before.to_bits()
    }

    /// Forgets the hover and the press; `true` if either was shown.
    pub(crate) fn forget_pointer(&mut self) -> bool {
        let shown = self.view.hover.is_some() || self.view.pressed.is_some();
        self.view.hover = None;
        self.view.pressed = None;
        shown
    }
}

/// Agent usage's sample data: only in a debug build launched with `--dev-usage-fixture` (S24);
/// a release build does not even compile it.
#[cfg(debug_assertions)]
fn sample_usage() -> UsageState {
    UsageState::new(
        dolf_ui::views::usage::fixture(),
        UsageSource::Read("14:05".to_owned()),
    )
}

/// The Agent usage tab: the open one if there is one (there is never more than one), else a new
/// one at the end with `state()` (not activated). `None` when the tab limit is reached.
pub(crate) fn usage_tab(tabs: &mut Tabs, state: impl FnOnce() -> UsageState) -> Option<TabId> {
    if let Some(tab) = tabs.iter().find(|tab| tab.usage().is_some()) {
        return Some(tab.id);
    }
    tabs.new_view(TabContent::Usage(Box::new(state())))
}

/// What Esc does in New session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Escape {
    /// The agent menu was open, and is closed now.
    MenuClosed,
    /// The tab is to be closed.
    CloseTab,
    /// Nothing: the view is the only tab, and Esc dismisses a view, it never quits the app
    /// (the tab's × and `Ctrl+Shift+W` still close it, and with it the window).
    Stay,
}

/// What Esc (the key, or Agent usage's "esc" chip) does in a view with `tabs` tabs open:
/// New session's open agent menu (`view`) closes first; then the tab closes, unless it is the
/// only one.
pub(crate) fn view_escape_of(view: Option<&mut NewSessionState>, tabs: usize) -> Escape {
    match view.map(NewSessionState::on_escape) {
        Some(Escape::MenuClosed) => Escape::MenuClosed,
        _ if tabs <= 1 => Escape::Stay,
        _ => Escape::CloseTab,
    }
}

/// What a key-down does in a view (besides the tab shortcuts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewKey {
    /// Enter: Open terminal.
    Enter,
    /// Esc: close the menu, else the tab.
    Escape,
    /// F5: Agent usage reads the logs again.
    Refresh,
}

/// The view action of `key`: only a first press (not an auto-repeat) of Enter, Esc or F5 without
/// `Ctrl`, `Alt` or `AltGr`. Holding the key never repeats the action.
pub(crate) fn view_key(key: &KeyInput) -> Option<ViewKey> {
    let m = key.mods;
    if m.ctrl || m.alt || m.alt_gr || key.repeat {
        return None;
    }
    match key.vk {
        VK_RETURN => Some(ViewKey::Enter),
        VK_ESCAPE => Some(ViewKey::Escape),
        VK_F5 => Some(ViewKey::Refresh),
        _ => None,
    }
}

/// The keys that went down while a view was active and are not released yet (modifiers too:
/// `Ctrl` of a `Ctrl+Tab` that left the view). The terminal that becomes active never saw them
/// go down, so their auto-repeats and their releases are dropped: a key-up without its
/// key-down never reaches a shell.
#[derive(Debug, Default)]
pub(crate) struct ViewHeld(Vec<u16>);

impl ViewHeld {
    /// A key-down a view saw. Each virtual key is kept once, so the set is bounded by the keys
    /// of the keyboard.
    pub(crate) fn view_down(&mut self, vk: u16) {
        if !self.0.contains(&vk) {
            self.0.push(vk);
        }
    }

    /// A key-down arriving at a terminal: `true` if it is the auto-repeat of a key held since
    /// a view (Enter held after Open terminal, Esc held after the view closed, Ctrl of a
    /// `Ctrl+Tab`), which is dropped. A new press is the terminal's own, and so is its release.
    pub(crate) fn terminal_down(&mut self, key: &KeyInput) -> bool {
        if key.repeat {
            return self.0.contains(&key.vk);
        }
        self.0.retain(|&vk| vk != key.vk);
        false
    }

    /// A key-up: `true` if its key went down in a view (it is dropped, once).
    pub(crate) fn up(&mut self, vk: u16) -> bool {
        let before = self.0.len();
        self.0.retain(|&held| held != vk);
        self.0.len() != before
    }
}

/// A click on New session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewAction {
    Folder,
    OpenTerminal,
    ToggleMenu,
    /// An agent of the menu, by index into the detected agents.
    PickAgent(usize),
}

/// Whether `hit` acts on a click (and so shows a hover): the prompt and the model and
/// permission selectors are disabled.
fn actionable(hit: NewSessionHit) -> bool {
    !matches!(
        hit,
        NewSessionHit::Prompt | NewSessionHit::Model | NewSessionHit::Permissions
    )
}

fn action_of(hit: NewSessionHit) -> Option<ViewAction> {
    match hit {
        NewSessionHit::Folder => Some(ViewAction::Folder),
        NewSessionHit::OpenTerminal => Some(ViewAction::OpenTerminal),
        NewSessionHit::AgentSelector => Some(ViewAction::ToggleMenu),
        NewSessionHit::AgentItem(i) => Some(ViewAction::PickAgent(i)),
        NewSessionHit::Prompt | NewSessionHit::Model | NewSessionHit::Permissions => None,
    }
}

impl NewSessionState {
    pub(crate) fn new(folder: PathBuf) -> NewSessionState {
        NewSessionState {
            folder,
            branch: None,
            branch_gen: 0,
            selected_agent: None,
            menu_open: false,
            hover: None,
            pressed: None,
            drawn: None,
        }
    }

    /// Takes the folder the picker gave (S22): used only if it is a valid `starting_directory`
    /// on a drive letter; `true` if the folder changed (its branch is then unknown until read
    /// again).
    pub(crate) fn set_folder(&mut self, picked: Option<PathBuf>) -> bool {
        let Some(folder) = picked else {
            return false;
        };
        if !acceptable_folder(&folder) {
            debug!("picked folder refused: not a valid drive-letter folder");
            return false;
        }
        self.folder = folder;
        self.branch = None;
        self.branch_gen += 1;
        true
    }

    /// Esc: closes the agent menu if it is open, else asks for the tab to be closed.
    pub(crate) fn on_escape(&mut self) -> Escape {
        if std::mem::take(&mut self.menu_open) {
            Escape::MenuClosed
        } else {
            Escape::CloseTab
        }
    }

    /// Forgets the hover and the press (the tab is left, or the pointer left the view); `true`
    /// if either was shown.
    pub(crate) fn forget_pointer(&mut self) -> bool {
        let shown = self.hover.is_some() || self.pressed.is_some();
        self.hover = None;
        self.pressed = None;
        shown
    }

    /// The pointer moved over `hit`; `true` if the hover changed.
    pub(crate) fn on_move(&mut self, hit: Option<NewSessionHit>) -> bool {
        let hover = hit.filter(|h| actionable(*h));
        std::mem::replace(&mut self.hover, hover) != hover
    }

    /// The left button went down on `hit`; `true` if what is shown changed. A press outside
    /// the open menu closes it.
    pub(crate) fn on_down(&mut self, hit: Option<NewSessionHit>) -> bool {
        if self.menu_open
            && !matches!(
                hit,
                Some(NewSessionHit::AgentSelector | NewSessionHit::AgentItem(_))
            )
        {
            self.menu_open = false;
            self.pressed = None;
            return true;
        }
        let pressed = hit.filter(|h| actionable(*h));
        std::mem::replace(&mut self.pressed, pressed) != pressed
    }

    /// The left button went up on `hit`: whether what is shown changed, and the click's action
    /// when it is released over the element it was pressed on.
    pub(crate) fn on_up(&mut self, hit: Option<NewSessionHit>) -> (bool, Option<ViewAction>) {
        let Some(pressed) = self.pressed.take() else {
            return (false, None);
        };
        let action = (hit == Some(pressed)).then(|| action_of(pressed)).flatten();
        (true, action)
    }

    /// What the view draws, with `detected` the agents found on `PATH` (in `AGENTS` order).
    pub(crate) fn model(&self, detected: &[LogoId], focused: bool) -> NewSessionModel {
        let agents: Vec<(String, LogoId)> = detected_agents(detected)
            .map(|(_, name, logo)| (name.to_owned(), logo))
            .collect();
        let selected = self
            .selected_agent
            .and_then(|chosen| detected_agents(detected).position(|(index, _, _)| index == chosen));
        let project = self
            .folder
            .file_name()
            .map_or_else(|| self.folder.to_string_lossy(), |n| n.to_string_lossy())
            .into_owned();
        NewSessionModel {
            folder: self.folder.to_string_lossy().into_owned(),
            project,
            branch: self.branch.clone(),
            agents,
            selected,
            menu_open: self.menu_open,
            hover: self.hover,
            pressed: self.pressed,
            focused,
        }
    }

    /// The element of the last frame under `p` (DIPs).
    fn hit(&self, p: (f32, f32)) -> Option<NewSessionHit> {
        self.drawn.as_ref().and_then(|(l, m)| l.hit(m, p))
    }
}

/// The detected agents in `AGENTS` order: (index into `AGENTS`, name, logo).
fn detected_agents(detected: &[LogoId]) -> impl Iterator<Item = (usize, &'static str, LogoId)> {
    AGENTS
        .iter()
        .enumerate()
        .filter(|(_, (_, logo))| detected.contains(logo))
        .map(|(i, &(name, logo))| (i, name, logo))
}

/// The index into `AGENTS` of the agent called `name`.
pub(crate) fn agent_index(name: Option<&str>) -> Option<usize> {
    let name = name?;
    AGENTS.iter().position(|(n, _)| *n == name)
}

/// Whether `path` is on a drive letter (`C:\...` or `\\?\C:\...`): only such folders are read
/// for a branch or used from the picker, never a UNC share (which would send the user's
/// credentials to the server) or a device path.
pub(crate) fn is_drive_path(path: &Path) -> bool {
    matches!(
        path.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
    ) && path.is_absolute()
}

/// Whether `folder` may be used and remembered: a valid `starting_directory` on a drive letter.
/// Only the text is checked (no file system access).
pub(crate) fn acceptable_folder(folder: &Path) -> bool {
    validate_starting_directory(folder).is_ok() && is_drive_path(folder)
}

/// The folder a new New session starts in: the folder of the last active terminal tab (`last`)
/// while it is open, else `fallback()`, else none (empty).
pub(crate) fn initial_folder(
    tabs: &Tabs,
    last: Option<TabId>,
    fallback: impl FnOnce() -> Option<PathBuf>,
) -> PathBuf {
    last.and_then(|id| tabs.get(id))
        .and_then(Tab::focused_pane)
        .and_then(|t| t.cwd.clone())
        .or_else(fallback)
        .unwrap_or_default()
}

/// The label of `pane` in its sidebar row (what `tab_label` shows of its title or shell).
pub(crate) fn pane_label(pane: &Pane) -> &str {
    dolf_ui::tab_label(&pane.title, &pane.shell_name)
}

/// The label of `tab` in the title bar (for a terminal, its focused pane's label).
pub(crate) fn tab_label(tab: &Tab) -> &str {
    match &tab.content {
        TabContent::Terminal(_) => tab.focused_pane().map_or("", pane_label),
        TabContent::NewSession(_) => NEW_SESSION_TITLE,
        TabContent::Usage(_) => USAGE_TITLE,
    }
}

/// The title the window shows for `tab` (before the `" — DolfTerm"` suffix): the focused
/// pane's shell title (none when empty), or the view's label.
pub(crate) fn window_label(tab: &Tab) -> &str {
    match &tab.content {
        TabContent::Terminal(_) => tab.title(),
        TabContent::NewSession(_) | TabContent::Usage(_) => tab_label(tab),
    }
}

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
    pub(super) fn read_branch(&self, id: TabId) {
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
    pub(super) fn on_branches(&mut self) -> Control {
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
    pub(super) fn remember(&mut self, view: &NewSessionState) {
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

    /// A key-down while a view is active: the tab shortcuts work, Enter (New session: Open
    /// terminal) and Esc (New session: close the menu, else the tab; Agent usage: close the tab;
    /// never the only tab) act, F5 reads the logs of Agent usage again, and every other key (text, `Ctrl+C`, `Ctrl+V`...) does nothing.
    /// The key's character and release never reach a session, even when the key made a
    /// terminal tab active (Enter, Esc, `Ctrl+Tab`).
    pub(super) fn on_view_key(&mut self, window: &Window, key: &KeyInput) -> Control {
        self.view_keys.view_down(key.vk);
        let control = if let Some(command) = dolf_ui::shortcut(key, false, 1) {
            match command {
                dolf_ui::Command::NewTab
                | dolf_ui::Command::CloseTab
                | dolf_ui::Command::NextTab
                | dolf_ui::Command::PrevTab => self.run_tab_command(window, command),
                // Nothing to copy, paste, scroll or split in a view.
                dolf_ui::Command::Copy
                | dolf_ui::Command::Paste
                | dolf_ui::Command::Scroll(_)
                | dolf_ui::Command::SplitAuto
                | dolf_ui::Command::SplitDown
                | dolf_ui::Command::SplitRight
                | dolf_ui::Command::FocusPane(_) => Control::Idle,
            }
        } else {
            match view_key(key) {
                Some(ViewKey::Enter) => self.view_enter(window),
                Some(ViewKey::Escape) => self.view_escape(window),
                Some(ViewKey::Refresh) => {
                    self.refresh_usage();
                    Control::Idle
                }
                None => Control::Idle,
            }
        };
        super::input::consume_active(&mut self.tabs);
        merge(control, self.pending_frame())
    }

    /// Whether a key-up is the release of a key that went down in a view (or arrives while a
    /// view is active): then it is dropped.
    pub(super) fn view_key_up(&mut self, key: &KeyInput) -> bool {
        let held = self.view_keys.up(key.vk);
        held || !self.tabs.active().is_some_and(Tab::is_terminal)
    }

    /// Enter in New session: Open terminal (S20: only while focused).
    fn view_enter(&mut self, window: &Window) -> Control {
        if !chrome_click_accepted(self.focused) {
            debug!("view key ignored: window not focused");
            return Control::Idle;
        }
        match self.tabs.active() {
            Some(tab) if tab.new_session().is_some() => {
                let id = tab.id;
                self.open_terminal_from(window, id)
            }
            _ => Control::Idle,
        }
    }

    /// Esc in a view: closes New session's agent menu, else the tab (S20: only while focused).
    fn view_escape(&mut self, window: &Window) -> Control {
        if !chrome_click_accepted(self.focused) {
            debug!("view key ignored: window not focused");
            return Control::Idle;
        }
        let tabs = self.tabs.len();
        let escape = match self.tabs.active_mut() {
            Some(tab) => view_escape_of(tab.new_session_mut(), tabs),
            None => return Control::Idle,
        };
        self.apply_escape(window, escape)
    }

    /// Carries out what Esc decided.
    fn apply_escape(&mut self, window: &Window, escape: Escape) -> Control {
        match escape {
            Escape::MenuClosed => self.redraw(),
            Escape::CloseTab => self.close_active_tab(window),
            Escape::Stay => {
                debug!("view escape ignored: it is the only tab");
                Control::Idle
            }
        }
    }

    /// A pointer event in the pane of a view (the router gave it to the pane): hover, press
    /// and click on New session's elements, or on Agent usage's (plus its wheel).
    pub(super) fn view_pointer(&mut self, window: &Window, event: &WindowEvent) -> Control {
        let (WindowEvent::MouseDown { x, y, .. }
        | WindowEvent::MouseUp { x, y, .. }
        | WindowEvent::MouseMove { x, y, .. }
        | WindowEvent::Wheel { x, y, .. }) = *event
        else {
            return Control::Idle;
        };
        let p = self.chrome.to_dip(x, y);
        if self.tabs.active().and_then(Tab::usage).is_some() {
            return self.usage_pointer(window, event, p);
        }
        let Some(view) = self.tabs.active_mut().and_then(Tab::new_session_mut) else {
            return Control::Idle;
        };
        let hit = view.hit(p);
        let (redraw, action) = match *event {
            WindowEvent::MouseMove { .. } => (view.on_move(hit), None),
            WindowEvent::MouseDown {
                button: MouseButton::Left,
                ..
            } => (view.on_down(hit), None),
            WindowEvent::MouseUp {
                button: MouseButton::Left,
                ..
            } => view.on_up(hit),
            _ => (false, None),
        };
        let mut control = if redraw { self.redraw() } else { Control::Idle };
        if let Some(action) = action {
            if chrome_click_accepted(self.focused) {
                control = merge(control, self.run_view_action(window, action));
            } else {
                debug!("view click ignored: window not focused");
            }
        }
        control
    }

    /// A pointer event in Agent usage's pane at `p` (DIPs): hover (a model's tooltip), press,
    /// click (range, agent filter, esc) and the wheel. Clicks need the focus (S20); the hover
    /// and the wheel do not. A hover redraws only when it changes.
    fn usage_pointer(&mut self, window: &Window, event: &WindowEvent, p: (f32, f32)) -> Control {
        let pane = self.chrome.layout().pane;
        let focused = chrome_click_accepted(self.focused);
        let Some(usage) = self.tabs.active_mut().and_then(Tab::usage_mut) else {
            return Control::Idle;
        };
        let hit = usage.layout(pane).hit(p);
        let (redraw, action) = match *event {
            WindowEvent::MouseMove { .. } => (usage.on_move(hit), None),
            WindowEvent::MouseDown {
                button: MouseButton::Left,
                ..
            } => (usage.on_down(hit), None),
            WindowEvent::MouseUp {
                button: MouseButton::Left,
                ..
            } => usage.on_up(hit),
            // The wheel is exempt from the S20 focus gate, like the hover: it only moves the
            // scroll offset and runs nothing, and Windows 11 scrolls inactive windows.
            WindowEvent::Wheel { delta, mods, .. } if !mods.ctrl => {
                // Read on every wheel event, so a change of the Windows setting applies at once.
                let scrolled = usage.on_wheel(delta, wheel_scroll_lines(), pane);
                // What is under the pointer moved with the content.
                let hover = usage.layout(pane).hit(p);
                (usage.on_move(hover) || scrolled, None)
            }
            _ => (false, None),
        };
        let mut control = if redraw { self.redraw() } else { Control::Idle };
        let Some(action) = action else {
            return control;
        };
        if !focused {
            debug!("view click ignored: window not focused");
            return control;
        }
        debug!(?action, "usage click");
        if action == UsageAction::Close {
            let escape = view_escape_of(None, self.tabs.len());
            return merge(control, self.apply_escape(window, escape));
        }
        if self
            .tabs
            .active_mut()
            .and_then(Tab::usage_mut)
            .is_some_and(|usage| usage.apply(action))
        {
            control = merge(control, self.redraw());
        }
        control
    }

    /// The title bar's Agent usage icon: activates the Agent usage tab, opening it first if
    /// there is none (S20 was checked by the chrome).
    pub(super) fn open_usage(&mut self, window: &Window) -> Control {
        let existed = self.tabs.iter().any(|tab| tab.usage().is_some());
        #[cfg(debug_assertions)]
        let fixture = self.usage_fixture;
        let source = self.usage.source();
        // The state is built only for a new tab, never when the icon activates the open one.
        let state = || {
            #[cfg(debug_assertions)]
            if fixture {
                return sample_usage();
            }
            UsageState::new(UsageData::default(), source)
        };
        let Some(id) = usage_tab(&mut self.tabs, state) else {
            debug!(
                max = super::tabs::MAX_TABS,
                "agent usage ignored: the tab limit is reached"
            );
            return Control::Idle;
        };
        if !existed {
            info!(
                tab = id.0,
                tabs = self.tabs.len(),
                "agent usage view opened"
            );
        }
        match self.tabs.index_of(id) {
            // The icon of the view already shown reads the logs again.
            Some(index) if index == self.tabs.active_index() => {
                self.refresh_usage();
                Control::Idle
            }
            Some(index) => self.show_tab(window, index),
            None => Control::Idle,
        }
    }

    /// The pointer left the view's pane: its hover ends; `true` if it was shown.
    pub(super) fn view_pointer_left(&mut self) -> bool {
        let Some(tab) = self.tabs.active_mut() else {
            return false;
        };
        if let Some(usage) = tab.usage_mut() {
            return std::mem::take(&mut usage.view.hover).is_some();
        }
        tab.new_session_mut()
            .is_some_and(|view| std::mem::take(&mut view.hover).is_some())
    }

    /// Carries out a click on New session (already through the focus gate).
    fn run_view_action(&mut self, window: &Window, action: ViewAction) -> Control {
        let Some(id) = self.tabs.active().map(|tab| tab.id) else {
            return Control::Idle;
        };
        debug!(?action, "view click");
        match action {
            ViewAction::Folder => self.pick_view_folder(window, id),
            ViewAction::OpenTerminal => self.open_terminal_from(window, id),
            ViewAction::ToggleMenu => {
                if let Some(view) = self.tabs.by_id(id).and_then(Tab::new_session_mut) {
                    view.menu_open = !view.menu_open;
                }
                self.redraw()
            }
            ViewAction::PickAgent(i) => {
                let chosen = detected_agents(&self.chrome.agents)
                    .nth(i)
                    .map(|(index, _, _)| index);
                if let Some(view) = self.tabs.by_id(id).and_then(Tab::new_session_mut) {
                    if chosen.is_some() {
                        view.selected_agent = chosen;
                    }
                    view.menu_open = false;
                }
                self.redraw()
            }
        }
    }

    /// The folder button: the picker (modal) starts in the current folder; the folder it gives
    /// is validated (S22) and its branch read again. The path is never logged.
    fn pick_view_folder(&mut self, window: &Window, id: TabId) -> Control {
        let Some(current) = self
            .tabs
            .get(id)
            .and_then(Tab::new_session)
            .map(|view| view.folder.clone())
        else {
            return Control::Idle;
        };
        let initial = is_drive_path(&current).then_some(current.as_path());
        let picked = self.host.pick_folder(window, initial);
        let changed = self
            .tabs
            .by_id(id)
            .and_then(Tab::new_session_mut)
            .is_some_and(|view| view.set_folder(picked));
        if !changed {
            return self.pending_frame();
        }
        info!(tab = id.0, "new session folder changed");
        self.read_branch(id);
        self.redraw()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tabs::{TabContent, Tabs};
    use super::*;
    use dolf_term::GridSize;

    fn grid() -> GridSize {
        GridSize::new(80, 24)
    }

    fn empty_usage() -> UsageState {
        UsageState::new(UsageData::default(), UsageSource::Reading)
    }

    #[test]
    fn new_session_folder_falls_back_without_a_terminal_tab() {
        let mut tabs = Tabs::default();
        let view = tabs
            .new_view(TabContent::NewSession(NewSessionState::new(PathBuf::new())))
            .unwrap();
        let home = PathBuf::from(r"C:\Users\someone");
        // No terminal tab: the configured folder, else the profile.
        assert_eq!(
            initial_folder(&tabs, Some(view), || Some(home.clone())),
            home
        );
        assert_eq!(initial_folder(&tabs, None, || None), PathBuf::new());
        // The last active terminal's folder wins.
        let term = tabs.new_tab(grid()).unwrap();
        let dir = PathBuf::from(r"C:\dev\project");
        tabs.by_id(term)
            .and_then(|t| t.focused_pane_mut())
            .unwrap()
            .cwd = Some(dir.clone());
        assert_eq!(
            initial_folder(&tabs, Some(term), || Some(home.clone())),
            dir
        );
        // A closed one falls back again.
        let _ = tabs.close(term);
        assert_eq!(
            initial_folder(&tabs, Some(term), || Some(home.clone())),
            home
        );
    }

    #[test]
    fn picked_folder_is_validated() {
        let start = PathBuf::from(r"C:\dev");
        let mut s = NewSessionState::new(start.clone());
        let long = PathBuf::from(format!(r"C:\{}", "a".repeat(5000)));
        for bad in [
            PathBuf::from("relativa"),
            PathBuf::from("C:\\a\u{202e}b"),
            PathBuf::from("C:\\a\u{7}b"),
            long,
            PathBuf::from(r"\\server\share\dir"),
            PathBuf::from(r"\\?\GLOBALROOT\Device\x"),
        ] {
            assert!(!s.set_folder(Some(bad.clone())), "{}", bad.display());
            assert_eq!(s.folder, start, "{}", bad.display());
        }
        assert!(!s.set_folder(None), "a cancelled picker changes nothing");
        assert_eq!(s.folder, start);
        let generation = s.branch_gen;
        assert!(s.set_folder(Some(PathBuf::from(r"D:\work"))));
        assert_eq!(s.folder, Path::new(r"D:\work"));
        assert_ne!(s.branch_gen, generation, "the branch is read again");
        assert_eq!(s.branch, None);
    }

    fn key(vk: u16, repeat: bool, ctrl: bool) -> KeyInput {
        KeyInput {
            vk,
            scan: 0,
            mods: dolf_window::KeyMods {
                ctrl,
                ..dolf_window::KeyMods::default()
            },
            repeat,
            base_char: None,
            extended: false,
            control: 0,
            unicode: None,
        }
    }

    #[test]
    fn escape_back_to_a_terminal_swallows_its_char() {
        use super::super::input::{Encoded, KeyboardEvent, consume_active};
        for win32 in [false, true] {
            let mut tabs = Tabs::default();
            let _ = tabs.new_tab(grid());
            let view = tabs
                .new_view(TabContent::NewSession(NewSessionState::new(PathBuf::new())))
                .unwrap();
            assert!(tabs.activate(1));
            // Esc closes the view (its neighbour, the terminal, becomes active), then
            // `on_view_key` consumes the key in whatever terminal is active now.
            let _ = tabs.close(view);
            consume_active(&mut tabs);
            let term = tabs.focused_pane_mut().unwrap();
            let sent = term
                .keyboard
                .translate(win32, KeyboardEvent::Text('\u{1b}'));
            let nothing = if win32 {
                Encoded::Win32(Vec::new())
            } else {
                Encoded::Vt(Vec::new())
            };
            assert_eq!(sent, nothing, "win32 = {win32}");
            // The swallow ends there: the next typed character goes through.
            assert_ne!(
                term.keyboard.translate(win32, KeyboardEvent::Text('a')),
                nothing
            );
        }
    }

    #[test]
    fn held_enter_or_escape_acts_once() {
        assert_eq!(
            view_key(&key(VK_RETURN, false, false)),
            Some(ViewKey::Enter)
        );
        assert_eq!(
            view_key(&key(VK_ESCAPE, false, false)),
            Some(ViewKey::Escape)
        );
        // Auto-repeats (lParam bit 30) do nothing in the view...
        assert_eq!(view_key(&key(VK_RETURN, true, false)), None);
        assert_eq!(view_key(&key(VK_ESCAPE, true, false)), None);
        assert_eq!(view_key(&key(VK_RETURN, false, true)), None, "Ctrl+Enter");
        assert_eq!(view_key(&key(0x41, false, false)), None);
        // ...and, once Enter opened a terminal, are dropped there until Enter is released.
        let mut held = ViewHeld::default();
        held.view_down(VK_RETURN);
        assert!(held.terminal_down(&key(VK_RETURN, true, false)));
        assert!(!held.terminal_down(&key(0x41, true, false)), "another key");
        assert!(held.up(VK_RETURN), "its release is dropped too");
        assert!(!held.terminal_down(&key(VK_RETURN, true, false)));
        // A new press in the terminal is the terminal's own, release included.
        held.view_down(VK_RETURN);
        assert!(!held.terminal_down(&key(VK_RETURN, false, false)));
        assert!(!held.up(VK_RETURN));
    }

    #[test]
    fn modifier_released_after_leaving_a_view_never_reaches_the_shell() {
        const VK_CONTROL: u16 = 0x11;
        const VK_TAB: u16 = 0x09;
        // Ctrl+Tab in a view: Ctrl and Tab go down there, then a terminal is active.
        let mut held = ViewHeld::default();
        held.view_down(VK_CONTROL);
        held.view_down(VK_TAB);
        // Ctrl still held auto-repeats into the terminal: dropped.
        assert!(held.terminal_down(&key(VK_CONTROL, true, true)));
        // Both releases are dropped, whatever their order.
        assert!(held.up(VK_TAB));
        assert!(
            held.up(VK_CONTROL),
            "Ctrl's key-up would reach the shell unmatched"
        );
        // Released once only: the next Ctrl press and release belong to the terminal.
        assert!(!held.terminal_down(&key(VK_CONTROL, false, true)));
        assert!(!held.up(VK_CONTROL));
    }

    #[test]
    fn escape_closes_menu_first_then_tab() {
        let mut s = NewSessionState::new(PathBuf::from(r"C:\dev"));
        s.menu_open = true;
        assert_eq!(s.on_escape(), Escape::MenuClosed);
        assert!(!s.menu_open);
        assert_eq!(s.on_escape(), Escape::CloseTab);
    }

    #[test]
    fn escape_on_the_only_tab_never_closes_it() {
        // Agent usage (no New session state): Esc and the "esc" chip.
        assert_eq!(view_escape_of(None, 1), Escape::Stay);
        assert_eq!(view_escape_of(None, 2), Escape::CloseTab);
        // New session: the open menu still closes first, then nothing happens.
        let mut s = NewSessionState::new(PathBuf::from(r"C:\dev"));
        s.menu_open = true;
        assert_eq!(view_escape_of(Some(&mut s), 1), Escape::MenuClosed);
        assert!(!s.menu_open);
        assert_eq!(view_escape_of(Some(&mut s), 1), Escape::Stay);
        assert_eq!(view_escape_of(Some(&mut s), 3), Escape::CloseTab);
    }

    #[test]
    fn branches_are_read_only_for_drive_letter_folders() {
        assert!(is_drive_path(Path::new(r"C:\dev")));
        assert!(is_drive_path(Path::new(r"\\?\C:\dev")));
        assert!(!is_drive_path(Path::new(r"\\server\share")));
        assert!(!is_drive_path(Path::new(r"\\.\pipe\x")));
        assert!(!is_drive_path(Path::new("relative")));
        assert!(!is_drive_path(Path::new("")));
    }

    #[test]
    fn a_click_acts_on_release_over_the_same_element() {
        use dolf_ui::NewSessionHit as H;
        let mut s = NewSessionState::new(PathBuf::from(r"C:\dev"));
        assert!(s.on_down(Some(H::Folder)));
        assert_eq!(s.on_up(Some(H::Folder)), (true, Some(ViewAction::Folder)));
        s.on_down(Some(H::OpenTerminal));
        assert_eq!(s.on_up(Some(H::Folder)).1, None, "released elsewhere");
        // The disabled selectors and the prompt do nothing, and are no hover.
        for hit in [H::Model, H::Permissions, H::Prompt] {
            s.on_down(Some(hit));
            assert_eq!(s.on_up(Some(hit)).1, None, "{hit:?}");
            assert!(!s.on_move(Some(hit)), "{hit:?}");
        }
        assert!(s.on_move(Some(H::AgentSelector)));
        assert!(
            !s.on_move(Some(H::AgentSelector)),
            "an unchanged hover draws nothing"
        );
        s.on_down(Some(H::AgentSelector));
        assert_eq!(
            s.on_up(Some(H::AgentSelector)).1,
            Some(ViewAction::ToggleMenu)
        );
        s.menu_open = true;
        s.on_down(Some(H::AgentItem(1)));
        assert_eq!(
            s.on_up(Some(H::AgentItem(1))).1,
            Some(ViewAction::PickAgent(1))
        );
        // A press outside the open menu closes it.
        assert!(s.on_down(None));
        assert!(!s.menu_open);
    }

    #[test]
    fn usage_icon_opens_one_tab_and_reactivates_it() {
        let mut tabs = Tabs::default();
        let _ = tabs.new_tab(grid());
        let first = usage_tab(&mut tabs, empty_usage).unwrap();
        assert!(tabs.activate(tabs.index_of(first).unwrap()));
        assert!(tabs.active().and_then(Tab::usage).is_some());
        // Back on the terminal, the icon again: the same tab, no new one.
        assert!(tabs.activate(0));
        let again = usage_tab(&mut tabs, || panic!("a second Agent usage tab")).unwrap();
        assert_eq!(again, first);
        assert!(tabs.activate(tabs.index_of(again).unwrap()));
        assert!(tabs.active().and_then(Tab::usage).is_some());
        let usage_tabs = tabs
            .iter()
            .filter(|t| matches!(t.content, TabContent::Usage(_)))
            .count();
        assert_eq!((tabs.len(), usage_tabs), (2, 1));
    }

    #[cfg(debug_assertions)]
    fn pane() -> RectF {
        RectF {
            x: 281.0,
            y: 44.0,
            w: 999.0,
            h: 756.0,
        }
    }

    // The fixture exists only in debug builds (S24).
    #[cfg(debug_assertions)]
    #[test]
    fn summary_is_recomputed_only_on_filter_change() {
        let mut u = sample_usage();
        let n = u.summaries;
        // Hover, press, scroll and frames never summarise again.
        assert!(u.on_move(Some(UsageHit::Model(0))));
        assert!(!u.on_move(Some(UsageHit::Model(0))), "unchanged hover");
        let _ = u.on_down(Some(UsageHit::Model(0)));
        let _ = u.on_up(Some(UsageHit::Model(0)));
        assert!(u.on_wheel(-120, WheelLines::Lines(3), pane()));
        for _ in 0..5 {
            let _ = u.layout(pane());
        }
        assert_eq!(u.summaries, n);
        // A range click does.
        let _ = u.on_down(Some(UsageHit::Range(Range::Days30)));
        let (_, action) = u.on_up(Some(UsageHit::Range(Range::Days30)));
        assert_eq!(action, Some(UsageAction::Range(Range::Days30)));
        assert!(u.apply(UsageAction::Range(Range::Days30)));
        assert_eq!((u.summaries, u.view.range), (n + 1, Range::Days30));
        // The same range again changes nothing.
        assert!(!u.apply(UsageAction::Range(Range::Days30)));
        assert_eq!(u.summaries, n + 1);
        // An agent filters; the same agent again clears the filter.
        assert!(u.apply(UsageAction::Agent(1)));
        assert_eq!((u.summaries, u.view.agent), (n + 2, Some(1)));
        assert_eq!(u.summary, view_summary(&u.data, &u.view));
        assert!(u.apply(UsageAction::Agent(1)));
        assert_eq!((u.summaries, u.view.agent), (n + 3, None));
    }

    // The fixture exists only in debug builds (S24).
    #[cfg(debug_assertions)]
    #[test]
    fn usage_clicks_act_on_release_and_models_only_hover() {
        let mut u = sample_usage();
        for hit in [
            UsageHit::Range(Range::All),
            UsageHit::Agent(0),
            UsageHit::Esc,
        ] {
            assert!(u.on_down(Some(hit)), "{hit:?}");
            assert!(u.on_up(Some(hit)).1.is_some(), "{hit:?}");
        }
        let _ = u.on_down(Some(UsageHit::Agent(0)));
        assert_eq!(
            u.on_up(Some(UsageHit::Agent(1))).1,
            None,
            "released elsewhere"
        );
        let _ = u.on_down(Some(UsageHit::Esc));
        assert_eq!(u.on_up(Some(UsageHit::Esc)).1, Some(UsageAction::Close));
        // A model row shows its tooltip on hover but is no button.
        assert!(!u.on_down(Some(UsageHit::Model(0))));
        assert_eq!(u.on_up(Some(UsageHit::Model(0))).1, None);
        // An agent index outside the data filters nothing.
        assert!(!u.apply(UsageAction::Agent(99)));
    }

    // The fixture exists only in debug builds (S24).
    #[cfg(debug_assertions)]
    #[test]
    fn usage_wheel_scrolls_lines_of_20_dip_and_keeps_partial_deltas() {
        let mut u = sample_usage();
        assert!(u.on_wheel(-120, WheelLines::Lines(3), pane()));
        assert!((u.view.scroll - 60.0).abs() < 1e-3, "{}", u.view.scroll);
        // A high-resolution wheel: three thirds of a notch are one notch.
        for _ in 0..3 {
            let _ = u.on_wheel(-40, WheelLines::Lines(3), pane());
        }
        assert!((u.view.scroll - 120.0).abs() < 1e-3, "{}", u.view.scroll);
        // Up past the top stops at 0; wheel scrolling turned off does nothing.
        assert!(u.on_wheel(1200, WheelLines::Lines(3), pane()));
        assert!(u.view.scroll.abs() < 1e-3);
        assert!(!u.on_wheel(1200, WheelLines::Lines(3), pane()));
        assert!(!u.on_wheel(-120, WheelLines::Lines(0), pane()));
        // A page per notch, and never past the end of the content.
        let short = RectF { h: 300.0, ..pane() };
        assert!(u.on_wheel(-120, WheelLines::Page, short));
        assert!((u.view.scroll - 300.0).abs() < 1e-3, "{}", u.view.scroll);
        let _ = u.on_wheel(-120 * 100, WheelLines::Page, pane());
        let end = UsageLayout::compute(pane(), &u.summary, &u.view).content_h - pane().h;
        assert!(
            (u.view.scroll - end).abs() < 1e-3,
            "{} vs {end}",
            u.view.scroll
        );
        // A taller pane (a resize) clamps the scroll again.
        let tall = RectF {
            h: 5000.0,
            ..pane()
        };
        let _ = u.layout(tall);
        assert!(u.view.scroll.abs() < 1e-3);
    }

    #[cfg(debug_assertions)]
    #[test]
    fn new_data_keeps_the_range_the_filter_and_the_scroll() {
        let mut u = empty_usage();
        assert!(u.apply(UsageAction::Range(Range::Days90)));
        let read = |at: &str| UsageSource::Read(at.to_owned());
        u.set_data(dolf_ui::views::usage::fixture(), read("10:00"));
        assert!(!u.view.empty);
        assert_eq!(u.view.range, Range::Days90);
        assert!(u.summary.input.value > 0);
        assert!(u.apply(UsageAction::Agent(1)));
        u.view.scroll = 40.0;
        let _ = u.on_move(Some(UsageHit::Model(0)));
        u.set_data(dolf_ui::views::usage::fixture(), read("10:05"));
        assert_eq!((u.view.agent, u.view.hover), (Some(1), None));
        assert!((u.view.scroll - 40.0).abs() < f32::EPSILON);
        assert_eq!(u.view.source, read("10:05"));
        // A reading that failed does not take away what is shown.
        u.set_data(UsageData::default(), UsageSource::Failed);
        assert_eq!((u.view.empty, &u.view.source), (false, &read("10:05")));
        let mut first = empty_usage();
        first.set_data(UsageData::default(), UsageSource::Failed);
        assert_eq!(first.view.source, UsageSource::Failed);
    }

    #[test]
    fn usage_starts_empty_without_data() {
        let u = empty_usage();
        assert!(u.view.empty);
        assert_eq!(u.view.source, UsageSource::Reading);
        assert_eq!(u.view.range, Range::Days7);
        #[cfg(debug_assertions)]
        assert!(!sample_usage().view.empty);
    }
}
