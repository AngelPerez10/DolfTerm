//! The state of a New session tab and what its buttons do.

use std::path::{Component, Path, PathBuf, Prefix};

use dolf_config::validate_starting_directory;
use dolf_render::LogoId;
use dolf_ui::{
    AGENTS, FieldLayout, Menu, NewSessionHit, NewSessionLayout, NewSessionModel, Permissions,
    Problem, PromptState, TextField,
};
use dolf_window::{Control, Window};
use tracing::{debug, info};

use super::keys::Escape;
use crate::agent_cli::FoundAgents;
use crate::app::Terminal;
use crate::app::fields::MAX_PROMPT_CHARS;
use crate::app::tabs::{Tab, TabId, Tabs};

/// The label of a New session tab, in the title bar and the window title.
pub(crate) const NEW_SESSION_TITLE: &str = "New session";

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
    pub(crate) permissions: Permissions,
    /// The open menu.
    pub(crate) menu: Option<Menu>,
    /// Why the agent did not start, until the user changes something.
    pub(crate) problem: Option<Problem>,
    pub(crate) hover: Option<NewSessionHit>,
    pub(crate) pressed: Option<NewSessionHit>,
    /// The layout and model of the last frame (DIPs), to hit-test what is on screen; `None`
    /// before the first frame. The layout needs a canvas to measure text, so it is computed
    /// while drawing.
    pub(crate) drawn: Option<(NewSessionLayout, NewSessionModel)>,
    /// The prompt: never logged nor saved (S27), and sent only to the agent (S28).
    pub(crate) prompt: TextField,
    /// The prompt as last drawn.
    pub(crate) prompt_laid: Option<FieldLayout>,
    /// The prompt gets the keys, while the view does.
    pub(crate) prompt_focused: bool,
}

/// A click on New session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViewAction {
    Folder,
    OpenTerminal,
    ToggleMenu(Menu),
    /// An agent of the menu, by index into the detected agents.
    PickAgent(usize),
    PickPermissions(Permissions),
    /// Start the agent, with the prompt if it says something.
    Send,
}

/// Whether `hit` acts on a click (and so shows a hover): the prompt takes its presses itself
/// (`fields`), and the model selector is disabled.
fn actionable(hit: NewSessionHit) -> bool {
    action_of(hit).is_some()
}

pub(crate) fn action_of(hit: NewSessionHit) -> Option<ViewAction> {
    match hit {
        NewSessionHit::Folder => Some(ViewAction::Folder),
        NewSessionHit::OpenTerminal => Some(ViewAction::OpenTerminal),
        NewSessionHit::AgentSelector => Some(ViewAction::ToggleMenu(Menu::Agent)),
        NewSessionHit::AgentItem(i) => Some(ViewAction::PickAgent(i)),
        NewSessionHit::PermissionsSelector => Some(ViewAction::ToggleMenu(Menu::Permissions)),
        NewSessionHit::PermissionsItem(mode) => Some(ViewAction::PickPermissions(mode)),
        NewSessionHit::Send => Some(ViewAction::Send),
        NewSessionHit::Prompt | NewSessionHit::Model => None,
    }
}

impl NewSessionState {
    pub(crate) fn new(folder: PathBuf) -> NewSessionState {
        NewSessionState {
            folder,
            branch: None,
            branch_gen: 0,
            selected_agent: None,
            permissions: Permissions::default(),
            menu: None,
            problem: None,
            hover: None,
            pressed: None,
            drawn: None,
            prompt: TextField::multi_line(MAX_PROMPT_CHARS),
            prompt_laid: None,
            prompt_focused: true,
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
        self.problem = None;
        true
    }

    /// The user chose `mode` in its menu. The note says what Enter does with it from then on.
    pub(super) fn set_permissions(&mut self, mode: Permissions) {
        self.permissions = mode;
        self.menu = None;
        self.problem = None;
    }

    /// The user changed the prompt: what Enter does may be another thing now.
    pub(in crate::app) fn on_prompt_edited(&mut self) {
        self.problem = None;
    }

    /// Esc: closes the open menu if there is one, else asks for the tab to be closed.
    pub(crate) fn on_escape(&mut self) -> Escape {
        if self.menu.take().is_some() {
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
        if self.menu.is_some() && hit.is_none() {
            self.menu = None;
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

    /// The name of the agent the user chose, here or the last time.
    pub(super) fn picked_agent(&self) -> Option<&'static str> {
        self.selected_agent
            .and_then(|index| AGENTS.get(index))
            .map(|&(name, _)| name)
    }

    /// Whether a press on `hit` is the send button's while the IME composes in the prompt. That
    /// text is not in the prompt yet: the press must not drop it, nor send the rest.
    pub(in crate::app) fn is_composing_on(&self, hit: Option<NewSessionHit>) -> bool {
        hit == Some(NewSessionHit::Send) && self.prompt.composition().is_some()
    }

    /// The chosen agent, while it is one of `found`, else the first that can be started from
    /// here: index into `AGENTS`, name and logo.
    pub(super) fn chosen(&self, found: &FoundAgents) -> Option<(usize, &'static str, LogoId)> {
        let chosen = detected_agents(&found.on_path)
            .find(|(index, _, _)| Some(*index) == self.selected_agent);
        chosen.or_else(|| detected_agents(&found.startable).next())
    }

    /// What the view draws, with the agents of this computer.
    pub(crate) fn model(&self, found: &FoundAgents, focused: bool) -> NewSessionModel {
        let agents: Vec<(String, LogoId)> = detected_agents(&found.on_path)
            .map(|(_, name, logo)| (name.to_owned(), logo))
            .collect();
        let chosen = self.chosen(found).map(|(_, _, logo)| logo);
        let selected = agents.iter().position(|(_, logo)| Some(*logo) == chosen);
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
            can_start: chosen.is_some_and(|logo| found.startable.contains(&logo)),
            prompt: PromptState::of(self.prompt.text(), MAX_PROMPT_CHARS),
            permissions: self.permissions,
            menu: self.menu,
            problem: self.problem.filter(|_| self.menu.is_none()),
            hover: self.hover,
            pressed: self.pressed,
            focused,
        }
    }

    /// The element of the last frame under `p` (DIPs).
    pub(in crate::app) fn hit(&self, p: (f32, f32)) -> Option<NewSessionHit> {
        self.drawn.as_ref().and_then(|(l, m)| l.hit(m, p))
    }
}

/// The detected agents in `AGENTS` order: (index into `AGENTS`, name, logo).
pub(super) fn detected_agents(
    detected: &[LogoId],
) -> impl Iterator<Item = (usize, &'static str, LogoId)> {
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

impl Terminal {
    /// Carries out a click on New session (already through the focus gate).
    pub(in crate::app) fn run_view_action(
        &mut self,
        window: &Window,
        action: ViewAction,
    ) -> Control {
        let Some(id) = self.tabs.active().map(|tab| tab.id) else {
            return Control::Idle;
        };
        debug!(?action, "view click");
        match action {
            ViewAction::Folder => self.pick_view_folder(window, id),
            ViewAction::OpenTerminal => self.open_terminal_from(window, id, None),
            ViewAction::Send => self.start_agent_from(window, id),
            ViewAction::ToggleMenu(menu) => {
                if let Some(view) = self.tabs.by_id(id).and_then(Tab::new_session_mut) {
                    view.menu = (view.menu != Some(menu)).then_some(menu);
                }
                self.redraw()
            }
            ViewAction::PickAgent(i) => {
                let chosen = detected_agents(&self.chrome.agents.on_path)
                    .nth(i)
                    .map(|(index, _, _)| index);
                if let Some(view) = self.tabs.by_id(id).and_then(Tab::new_session_mut) {
                    if chosen.is_some() {
                        view.selected_agent = chosen;
                        view.problem = None;
                    }
                    view.menu = None;
                }
                self.redraw()
            }
            ViewAction::PickPermissions(mode) => {
                if let Some(view) = self.tabs.by_id(id).and_then(Tab::new_session_mut) {
                    view.set_permissions(mode);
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
