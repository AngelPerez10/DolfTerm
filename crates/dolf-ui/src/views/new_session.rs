//! The New session view: folder, branch, prompt, agent and permissions pickers, and the disabled
//! model selector. Everything is in DIPs and tested with a recording canvas. Folder names,
//! branches and the prompt are drawn, never logged (D24, S27).

mod access;
mod draw;
mod layout;
mod menu;
mod permissions;

use dolf_render::{LogoId, RectF};

pub use draw::draw_new_session;
pub use layout::NewSessionLayout;
pub use menu::Menu;
pub use permissions::Permissions;

const LOGO: f32 = 16.0;
const ROW_H: f32 = 32.0;
const PROMPT_PAD: f32 = 14.0;

const OPEN_TERMINAL: &str = "Open terminal";
/// What the button that starts the agent is called: it shows an arrow.
pub const START: &str = "Start agent";
/// The model selector, which cannot be changed yet.
const MODEL: &str = "Default";

/// What the view shows; the owner keeps it up to date.
#[derive(Debug, Clone)]
pub struct NewSessionModel {
    /// The folder as shown to the user.
    pub folder: String,
    /// Last component of the folder.
    pub project: String,
    pub branch: Option<String>,
    /// Detected agents, in `AGENTS` order.
    pub agents: Vec<(String, LogoId)>,
    /// Index into `agents`.
    pub selected: Option<usize>,
    /// Whether the selected agent can be started from here.
    pub can_start: bool,
    pub prompt: PromptState,
    pub permissions: Permissions,
    /// The open menu.
    pub menu: Option<Menu>,
    /// Why the agent did not start, if it was asked to.
    pub problem: Option<Problem>,
    pub hover: Option<NewSessionHit>,
    pub pressed: Option<NewSessionHit>,
    pub focused: bool,
}

/// How much the prompt says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptState {
    /// Nothing, or only spaces.
    Empty,
    Written,
    /// No more fits: the end of a long paste may be missing.
    Full,
}

impl PromptState {
    /// That of `text` in a field of at most `max` characters.
    #[must_use]
    pub fn of(text: &str, max: usize) -> PromptState {
        if text.trim().is_empty() {
            PromptState::Empty
        } else if text.chars().count() < max {
            PromptState::Written
        } else {
            PromptState::Full
        }
    }
}

/// Why an agent did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// Its folder is gone, or no program can start there.
    Folder,
    /// It is not there any more, or Windows did not start it.
    Agent,
}

/// What Enter does in the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnEnter {
    /// With a menu open, the user was choosing.
    CloseMenu,
    OpenTerminal,
    StartAgent,
    /// There is something to ask and nobody to ask it to.
    Nothing,
}

impl NewSessionModel {
    /// What Enter does: nothing the user wrote is dropped to open a terminal.
    #[must_use]
    pub fn on_enter(&self) -> OnEnter {
        match (self.menu, self.prompt) {
            (Some(_), _) => OnEnter::CloseMenu,
            (None, PromptState::Empty) => OnEnter::OpenTerminal,
            (None, _) if self.can_start => OnEnter::StartAgent,
            (None, _) => OnEnter::Nothing,
        }
    }

    /// The name shown in the agent selector.
    fn agent_name(&self) -> &str {
        self.selected
            .and_then(|i| self.agents.get(i))
            .map_or("No agent", |(name, _)| name.as_str())
    }

    /// What the prompt says while it is empty.
    fn placeholder(&self) -> String {
        format!("What should we build in {}?", self.project)
    }

    /// The note under the prompt: why the agent did not start or, with nothing to tell, what Enter
    /// does. It says the permissions too, since their selector may not fit.
    fn note(&self) -> String {
        let agent = self.agent_name();
        match self.problem {
            Some(Problem::Folder) => return "This folder cannot be used".to_owned(),
            Some(Problem::Agent) => return format!("{agent} did not start"),
            None => {}
        }
        match self.on_enter() {
            OnEnter::CloseMenu => "Enter closes the menu".to_owned(),
            OnEnter::OpenTerminal => "Enter opens a terminal".to_owned(),
            OnEnter::StartAgent => {
                let how = match self.permissions {
                    Permissions::Ask => "",
                    Permissions::Settings => " with its settings",
                    Permissions::Full => " with full access",
                };
                let full = match self.prompt {
                    PromptState::Full => ". The prompt is full",
                    PromptState::Empty | PromptState::Written => "",
                };
                format!("Enter starts {agent}{how}{full}")
            }
            OnEnter::Nothing if self.selected.is_none() => "No agent to ask".to_owned(),
            OnEnter::Nothing => format!("Open {agent} from a terminal"),
        }
    }
}

/// An element of the view the pointer can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewSessionHit {
    Folder,
    OpenTerminal,
    AgentSelector,
    /// A row of the agent menu, by index into [`NewSessionModel::agents`].
    AgentItem(usize),
    Prompt,
    /// The button that starts the agent; no hit while it cannot be started.
    Send,
    /// Disabled; exists so a click on it is swallowed (spec 6.4).
    Model,
    PermissionsSelector,
    PermissionsItem(Permissions),
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}

#[cfg(test)]
mod tests;
