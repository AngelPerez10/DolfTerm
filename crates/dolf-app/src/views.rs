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
//! Every view action goes through the focus gate of S20. Folder paths, branches and agent names
//! are drawn, never logged (D24).

use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};
use std::thread;

use dolf_config::state::State;
use dolf_config::validate_starting_directory;
use dolf_render::LogoId;
use dolf_ui::{AGENTS, NewSessionHit, NewSessionLayout, NewSessionModel};
use dolf_window::{Control, KeyInput, MouseButton, Window, WindowEvent};
use tracing::{debug, info, warn};

use super::tabs::{Tab, TabContent, TabId, Tabs};
use super::{Shared, Terminal, lock, merge};
use crate::host::chrome_click_accepted;

/// `VK_RETURN` and `VK_ESCAPE`.
const VK_RETURN: u16 = 0x0D;
const VK_ESCAPE: u16 = 0x1B;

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

/// The state of the Agent usage tab (Task 9).
#[derive(Debug, Default)]
pub(crate) struct UsageState;

/// What Esc does in New session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Escape {
    /// The agent menu was open, and is closed now.
    MenuClosed,
    /// The tab is to be closed.
    CloseTab,
}

/// What a key-down does in a view (besides the tab shortcuts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewKey {
    /// Enter: Open terminal.
    Enter,
    /// Esc: close the menu, else the tab.
    Escape,
}

/// The view action of `key`: only a first press (not an auto-repeat) of Enter or Esc without
/// `Ctrl`, `Alt` or `AltGr`. Holding the key never repeats the action.
pub(crate) fn view_key(key: &KeyInput) -> Option<ViewKey> {
    let m = key.mods;
    if m.ctrl || m.alt || m.alt_gr || key.repeat {
        return None;
    }
    match key.vk {
        VK_RETURN => Some(ViewKey::Enter),
        VK_ESCAPE => Some(ViewKey::Escape),
        _ => None,
    }
}

/// Whether `key`, arriving at a terminal, is the auto-repeat of the key a view handled last
/// (`view_key`, until its release): Enter held after Open terminal, or Esc held after the view
/// closed. It is dropped, so it never reaches the shell.
pub(crate) fn repeats_view_key(view_key: Option<u16>, key: &KeyInput) -> bool {
    key.repeat && view_key == Some(key.vk)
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
        .and_then(Tab::terminal)
        .and_then(|t| t.cwd.clone())
        .or_else(fallback)
        .unwrap_or_default()
}

/// The label of `tab` in the title bar and the sidebar (for a terminal, what `tab_label` shows).
pub(crate) fn tab_label(tab: &Tab) -> &str {
    match &tab.content {
        TabContent::Terminal(t) => dolf_ui::tab_label(&tab.title, &t.shell_name),
        TabContent::NewSession(_) => NEW_SESSION_TITLE,
        TabContent::Usage(_) => USAGE_TITLE,
    }
}

/// The title the window shows for `tab` (before the `" — DolfTerm"` suffix): the shell's title
/// (none when empty), or the view's label.
pub(crate) fn window_label(tab: &Tab) -> &str {
    match &tab.content {
        TabContent::Terminal(_) => &tab.title,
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

    /// A key-down while a view is active: the tab shortcuts work, Enter and Esc act on New
    /// session, and every other key (text, `Ctrl+C`, `Ctrl+V`...) does nothing. The key's
    /// character and release never reach a session, even when the key made a terminal tab
    /// active (Enter, Esc, `Ctrl+Tab`).
    pub(super) fn on_view_key(&mut self, window: &Window, key: &KeyInput) -> Control {
        self.view_key = Some(key.vk);
        let control = if let Some(command) = dolf_ui::shortcut(key, false) {
            match command {
                dolf_ui::Command::NewTab
                | dolf_ui::Command::CloseTab
                | dolf_ui::Command::NextTab
                | dolf_ui::Command::PrevTab => self.run_tab_command(window, command),
                // Nothing to copy, paste or scroll in a view.
                dolf_ui::Command::Copy | dolf_ui::Command::Paste | dolf_ui::Command::Scroll(_) => {
                    Control::Idle
                }
            }
        } else {
            match view_key(key) {
                Some(ViewKey::Enter) => self.view_enter(window),
                Some(ViewKey::Escape) => self.view_escape(window),
                None => Control::Idle,
            }
        };
        super::input::consume_active(&mut self.tabs);
        merge(control, self.pending_frame())
    }

    /// Whether a key-up is the release of a key a view handled (or arrives while a view is
    /// active): then it is dropped.
    pub(super) fn view_key_up(&mut self, key: &KeyInput) -> bool {
        let handled = self.view_key == Some(key.vk);
        if handled {
            self.view_key = None;
        }
        handled || !self.tabs.active().is_some_and(Tab::is_terminal)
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
        let escape = match self.tabs.active_mut() {
            Some(tab) => match tab.new_session_mut() {
                Some(view) => view.on_escape(),
                None => Escape::CloseTab,
            },
            None => return Control::Idle,
        };
        match escape {
            Escape::MenuClosed => self.redraw(),
            Escape::CloseTab => self.close_active_tab(window),
        }
    }

    /// A pointer event in the pane of a view (the router gave it to the pane): hover, press
    /// and click on New session's elements.
    pub(super) fn view_pointer(&mut self, window: &Window, event: &WindowEvent) -> Control {
        let (WindowEvent::MouseDown { x, y, .. }
        | WindowEvent::MouseUp { x, y, .. }
        | WindowEvent::MouseMove { x, y, .. }) = *event
        else {
            return Control::Idle;
        };
        let p = self.chrome.to_dip(x, y);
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

    /// The pointer left the view's pane: its hover ends; `true` if it was shown.
    pub(super) fn view_pointer_left(&mut self) -> bool {
        self.tabs
            .active_mut()
            .and_then(Tab::new_session_mut)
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
        tabs.by_id(term).and_then(|t| t.terminal_mut()).unwrap().cwd = Some(dir.clone());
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
            let term = tabs.active_terminal_mut().unwrap();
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
        let held = Some(VK_RETURN);
        assert!(repeats_view_key(held, &key(VK_RETURN, true, false)));
        assert!(
            !repeats_view_key(held, &key(VK_RETURN, false, false)),
            "a new press"
        );
        assert!(
            !repeats_view_key(held, &key(0x41, true, false)),
            "another key"
        );
        assert!(!repeats_view_key(None, &key(VK_RETURN, true, false)));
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
}
