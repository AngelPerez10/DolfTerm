//! The New session view: folder, branch, prompt (sent to nobody yet), agent picker and the
//! disabled model and permission selectors. Everything is in DIPs and tested with a recording
//! canvas. Folder names, branches and the prompt are drawn, never logged (D24, S27).

mod draw;

use dolf_render::{Canvas, LogoId, RectF, TextStyle};

use draw::LOGO;

pub use draw::draw_new_session;

const MAX_COLUMN_W: f32 = 720.0;
const SIDE_MARGIN: f32 = 32.0;
const ROW_H: f32 = 32.0;
const GAP: f32 = 12.0;
const PROMPT_H: f32 = 120.0;
const PROMPT_PAD: f32 = 14.0;
const MENU_ROW_H: f32 = 32.0;

/// Space between the agent menu and its selector, and between the menu and the pane's edges.
const MENU_GAP: f32 = 4.0;

/// Width of the agent selector besides the name: padding, logo, gaps and chevron.
const AGENT_CHROME_W: f32 = 10.0 + LOGO + 6.0 + 6.0 + 12.0 + 10.0;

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
    pub menu_open: bool,
    pub hover: Option<NewSessionHit>,
    pub pressed: Option<NewSessionHit>,
    pub focused: bool,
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
    /// Disabled; exists so a click on it is swallowed (spec 6.4).
    Model,
    /// Disabled; exists so a click on it is swallowed (spec 6.4).
    Permissions,
}

/// Where everything of the view sits.
#[derive(Debug, Clone)]
pub struct NewSessionLayout {
    pub column: RectF,
    pub folder: RectF,
    pub branch: Option<RectF>,
    pub open_terminal: RectF,
    pub prompt: RectF,
    pub agent: RectF,
    pub model: RectF,
    pub permissions: RectF,
    /// Rows of the agent menu; one disabled row when no agent was found.
    pub menu: Vec<RectF>,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}

/// The top of the agent menu of `rows` rows: below the selector `agent` if it fits in `pane`,
/// else above it, else as low as the pane allows (over the selector), so every row stays on
/// screen and can be picked. Rows keep their height; only a pane shorter than the whole menu
/// (never at the minimum window size with the eight known agents) lets the last rows out.
fn menu_top(pane: RectF, agent: RectF, rows: usize) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let h = rows as f32 * MENU_ROW_H;
    let (top, bottom) = (pane.y + MENU_GAP, pane.y + pane.h - MENU_GAP);
    let below = agent.y + agent.h + MENU_GAP;
    let above = agent.y - MENU_GAP - h;
    if below + h <= bottom {
        below
    } else if above >= top {
        above
    } else {
        (bottom - h).max(top)
    }
}

/// The name shown in the agent selector.
fn agent_name(m: &NewSessionModel) -> &str {
    m.selected
        .and_then(|i| m.agents.get(i))
        .map_or("No agent", |(n, _)| n.as_str())
}

impl NewSessionLayout {
    /// The prompt box of the view in `pane`: it does not depend on any text.
    #[must_use]
    pub fn prompt_in(pane: RectF) -> RectF {
        let w = MAX_COLUMN_W.min((pane.w - 2.0 * SIDE_MARGIN).max(0.0));
        let top = pane.y + 48.0_f32.max((pane.h - 260.0) / 3.0);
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
        let open_w = (c.measure("Open terminal", TextStyle::BodySemi) + 32.0).min(col_w);
        let open_terminal = rect(left + col_w - open_w, top, open_w, ROW_H);
        let room = (open_terminal.x - GAP - left).max(0.0);
        let chrome_w = 8.0 + LOGO + 6.0 + 8.0;
        let folder_w = (chrome_w + c.measure(&m.folder, TextStyle::Body)).min(room);
        let folder = rect(left, top, folder_w, ROW_H);
        let after_folder = left + folder_w + 8.0;
        let branch = m.branch.as_deref().and_then(|b| {
            let free = open_terminal.x - GAP - after_folder;
            let bw = (c.measure(b, TextStyle::Small) + 16.0).min(free);
            (bw >= 40.0).then(|| rect(after_folder, top + 4.0, bw, ROW_H - 8.0))
        });

        // Bottom line.
        // If it does not fit the column, drop Permissions first, then Model, then shrink the
        // agent selector (its name is trimmed by `Canvas::text`).
        let name_w = c.measure(agent_name(m), TextStyle::Body);
        let agent_full = AGENT_CHROME_W + name_w;
        let model_w = c.measure("Default", TextStyle::Body) + 24.0;
        let perm_w = c.measure("Ask before changes", TextStyle::Body) + 24.0;
        let show_model = agent_full + 8.0 + model_w <= col_w;
        let show_perm = show_model && agent_full + 8.0 + model_w + 8.0 + perm_w <= col_w;
        let agent = rect(left, bottom_y, agent_full.min(col_w), ROW_H);
        let model = rect(
            agent.x + agent.w + 8.0,
            bottom_y,
            if show_model { model_w } else { 0.0 },
            if show_model { ROW_H } else { 0.0 },
        );
        let permissions = rect(
            model.x + model.w + 8.0,
            bottom_y,
            if show_perm { perm_w } else { 0.0 },
            if show_perm { ROW_H } else { 0.0 },
        );

        let menu_w = agent.w.max(180.0).min(col_w);
        let rows = m.agents.len().max(1);
        let menu_y = menu_top(pane, agent, rows);
        let menu = (0..rows)
            .map(|i| {
                #[allow(clippy::cast_precision_loss)]
                let off = i as f32 * MENU_ROW_H;
                rect(agent.x, menu_y + off, menu_w, MENU_ROW_H)
            })
            .collect();

        NewSessionLayout {
            column,
            folder,
            branch,
            open_terminal,
            prompt,
            agent,
            model,
            permissions,
            menu,
        }
    }

    /// The element under `p`. With the menu open only its rows and the selector answer; the
    /// rows first, since in a short pane the menu is drawn over the selector.
    #[must_use]
    pub fn hit(&self, m: &NewSessionModel, p: (f32, f32)) -> Option<NewSessionHit> {
        if m.menu_open {
            let row = self
                .menu
                .iter()
                .take(m.agents.len())
                .position(|r| r.contains(p))
                .map(NewSessionHit::AgentItem);
            if row.is_none() && self.agent.contains(p) {
                return Some(NewSessionHit::AgentSelector);
            }
            return row;
        }
        [
            (self.folder, NewSessionHit::Folder),
            (self.open_terminal, NewSessionHit::OpenTerminal),
            (self.agent, NewSessionHit::AgentSelector),
            (self.model, NewSessionHit::Model),
            (self.permissions, NewSessionHit::Permissions),
            (self.prompt, NewSessionHit::Prompt),
        ]
        .into_iter()
        .find(|(r, _)| r.contains(p))
        .map(|(_, h)| h)
    }
}

#[cfg(test)]
mod tests;
