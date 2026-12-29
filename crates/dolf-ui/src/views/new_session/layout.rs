//! Where everything of the view sits.

use dolf_render::{Canvas, RectF, TextStyle};

use super::menu::{Menu, rows};
use super::{
    LOGO, MODEL, NewSessionHit, NewSessionModel, OPEN_TERMINAL, PROMPT_PAD, Permissions, ROW_H,
    rect,
};

const MAX_COLUMN_W: f32 = 768.0;
const SIDE_MARGIN: f32 = 28.0;
const GAP: f32 = 8.0;
const PROMPT_H: f32 = 120.0;
/// Side of the button that starts the agent.
const SEND: f32 = 28.0;

/// Width of the permissions selector besides its label: padding, gap and chevron.
pub(super) const SELECTOR_CHROME_W: f32 = 10.0 + 6.0 + 12.0 + 10.0;

/// Width of the agent selector besides the name: the logo and its gap too.
pub(super) const AGENT_CHROME_W: f32 = SELECTOR_CHROME_W + LOGO + 6.0;

#[derive(Debug, Clone)]
pub struct NewSessionLayout {
    /// The whole view.
    pub pane: RectF,
    pub column: RectF,
    pub folder: RectF,
    pub branch: Option<RectF>,
    pub open_terminal: RectF,
    pub prompt: RectF,
    /// Inside the prompt's box, at its bottom right.
    pub send: RectF,
    pub agent: RectF,
    pub model: RectF,
    pub permissions: RectF,
    /// Rows of the open menu; one disabled row when no agent was found.
    pub menu: Vec<RectF>,
}

impl NewSessionLayout {
    /// The prompt box of the view in `pane`: it does not depend on any text.
    #[must_use]
    pub fn prompt_in(pane: RectF) -> RectF {
        let w = MAX_COLUMN_W.min((pane.w - 2.0 * SIDE_MARGIN).max(0.0));
        let block_h = 2.0 * (ROW_H + GAP) + PROMPT_H;
        // Leave more space below for the menus, even on short windows.
        let top = pane.y + ((pane.h - block_h) * 0.42).max(0.0);
        rect(pane.x + (pane.w - w) / 2.0, top + ROW_H + GAP, w, PROMPT_H)
    }

    /// Places the view in `pane`; `c` measures the text.
    #[must_use]
    pub fn compute(pane: RectF, m: &NewSessionModel, c: &mut dyn Canvas) -> NewSessionLayout {
        let prompt = NewSessionLayout::prompt_in(pane);
        let (left, col_w) = (prompt.x, prompt.w);
        let top = prompt.y - GAP - ROW_H;
        let bottom_y = prompt.y + PROMPT_H + GAP;
        let column = rect(left, top, col_w, ROW_H + GAP + PROMPT_H + GAP + ROW_H);

        // Top line: Open terminal on the right, folder and branch share the rest.
        let open_w = (c.measure(OPEN_TERMINAL, TextStyle::BodySemi) + 32.0).min(col_w);
        let open_terminal = rect(left + col_w - open_w, top, open_w, ROW_H);
        let room = (open_terminal.x - GAP - left).max(0.0);
        let chrome_w = 8.0 + LOGO + 6.0 + 8.0;
        let folder_w = (chrome_w + c.measure(&m.folder, TextStyle::Body)).min(room);
        let folder = rect(left, top, folder_w, ROW_H);
        let after_folder = left + folder_w + 8.0;
        let branch = m.branch.as_deref().and_then(|b| {
            let free = open_terminal.x - GAP - after_folder;
            let bw = (c.measure(b, TextStyle::Small) + 16.0 + crate::chrome::draw::BRANCH_MARK)
                .min(free);
            (bw >= 40.0).then(|| rect(after_folder, top + 4.0, bw, ROW_H - 8.0))
        });

        let send = rect(
            (prompt.x + prompt.w - PROMPT_PAD - SEND).max(prompt.x),
            prompt.y + prompt.h - PROMPT_PAD - SEND,
            SEND.min(prompt.w),
            SEND,
        );

        // Bottom line.
        // If it does not fit the column, drop Model first, which does nothing yet, then
        // Permissions, then shrink the agent selector (its name is trimmed by `Canvas::text`).
        let name_w = c.measure(m.agent_name(), TextStyle::Body);
        let agent_full = AGENT_CHROME_W + name_w;
        let model_w = c.measure(MODEL, TextStyle::Body) + 24.0;
        let perm_w = c.measure(m.permissions.label(), TextStyle::Body) + SELECTOR_CHROME_W;
        let show_perm = agent_full + 8.0 + perm_w <= col_w;
        let show_model = show_perm && agent_full + 8.0 + model_w + 8.0 + perm_w <= col_w;
        let agent = rect(left, bottom_y, agent_full.min(col_w), ROW_H);
        let model = rect(
            agent.x + agent.w + 8.0,
            bottom_y,
            if show_model { model_w } else { 0.0 },
            if show_model { ROW_H } else { 0.0 },
        );
        let permissions = rect(
            if show_model {
                model.x + model.w + 8.0
            } else {
                model.x
            },
            bottom_y,
            if show_perm { perm_w } else { 0.0 },
            if show_perm { ROW_H } else { 0.0 },
        );

        let menu = match m.menu {
            None => Vec::new(),
            Some(Menu::Agent) => rows(pane, column, agent, m.agents.len().max(1)),
            Some(Menu::Permissions) => rows(pane, column, permissions, Permissions::ALL.len()),
        };

        NewSessionLayout {
            pane,
            column,
            folder,
            branch,
            open_terminal,
            prompt,
            send,
            agent,
            model,
            permissions,
            menu,
        }
    }

    /// Where the note goes: left of the button that starts the agent, after the logo.
    pub(super) fn note(&self) -> RectF {
        let x = self.prompt.inset(PROMPT_PAD).x + LOGO + 8.0;
        let y = self.send.y + (self.send.h - LOGO) / 2.0;
        rect(x, y, (self.send.x - 8.0 - x).max(0.0), LOGO)
    }

    /// The element under `p`. With a menu open only its rows and its selector answer; the rows
    /// first, since in a short pane the menu is drawn over the selector.
    #[must_use]
    pub fn hit(&self, m: &NewSessionModel, p: (f32, f32)) -> Option<NewSessionHit> {
        let row = self.menu.iter().position(|r| r.contains(p));
        match m.menu {
            Some(Menu::Agent) => row
                .filter(|&i| i < m.agents.len())
                .map(NewSessionHit::AgentItem)
                .or_else(|| {
                    self.agent
                        .contains(p)
                        .then_some(NewSessionHit::AgentSelector)
                }),
            Some(Menu::Permissions) => row
                .and_then(|i| Permissions::ALL.get(i).copied())
                .map(NewSessionHit::PermissionsItem)
                .or_else(|| {
                    let over = self.permissions.contains(p);
                    over.then_some(NewSessionHit::PermissionsSelector)
                }),
            None => self.element(m, p),
        }
    }

    /// The element under `p` with no menu open.
    fn element(&self, m: &NewSessionModel, p: (f32, f32)) -> Option<NewSessionHit> {
        let send = m.can_start.then_some((self.send, NewSessionHit::Send));
        [
            (self.folder, NewSessionHit::Folder),
            (self.open_terminal, NewSessionHit::OpenTerminal),
            (self.agent, NewSessionHit::AgentSelector),
            (self.model, NewSessionHit::Model),
            (self.permissions, NewSessionHit::PermissionsSelector),
        ]
        .into_iter()
        .chain(send)
        .chain([(self.prompt, NewSessionHit::Prompt)])
        .find(|(r, _)| r.contains(p))
        .map(|(_, h)| h)
    }
}
