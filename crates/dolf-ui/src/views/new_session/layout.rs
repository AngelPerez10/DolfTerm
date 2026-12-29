//! Geometry of the new session view. All sizes are in DIPs.

use dolf_render::{Canvas, RectF, TextStyle};

use super::menu::{Menu, rows};
use super::{MODEL, NewSessionHit, NewSessionModel, OPEN_TERMINAL, Permissions, ROW_H, rect};
use crate::chrome::draw::BRANCH_MARK;
use crate::text_field::FieldLayout;

const MAX_COLUMN_W: f32 = 768.0;
const GAP: f32 = 8.0;
const HEADER_H: f32 = ROW_H + 4.0;
const ACTION_H: f32 = 42.0;
const SEND: f32 = 36.0;
/// Space for the keyboard hint and margins on a shared action row.
const NOTE_SPACE: f32 = 188.0;
const COMPACT_W: f32 = 600.0;
const NOTE_ROW: f32 = 46.0;
pub(super) const PAD: f32 = 8.0;
pub(super) const SELECTOR_CHROME: f32 = PAD + 6.0 + 12.0 + PAD;
pub(super) const SHIELD_W: f32 = 22.0;
pub(super) const TERMINAL_W: f32 = 24.0;

fn stacked(w: f32) -> bool {
    w < 676.0
}

fn prompt_style(w: f32) -> TextStyle {
    if w < COMPACT_W {
        TextStyle::KpiSmall
    } else {
        TextStyle::Kpi
    }
}

fn input_height(w: f32) -> f32 {
    (3.0 * FieldLayout::line_height(prompt_style(w))).max(104.0)
}

#[derive(Debug, Clone)]
pub struct NewSessionLayout {
    /// The whole view.
    pub pane: RectF,
    pub column: RectF,
    pub folder: RectF,
    pub branch: Option<RectF>,
    pub open_terminal: RectF,
    pub prompt: RectF,
    /// At the bottom right, next to the keyboard hint.
    pub send: RectF,
    pub agent: RectF,
    pub model: RectF,
    pub permissions: RectF,
    /// Rows of the open menu; one disabled row when no agent was found.
    pub menu: Vec<RectF>,
}

impl NewSessionLayout {
    /// Text-independent bounds shared with the window's pointer regions.
    #[must_use]
    pub fn prompt_in(pane: RectF) -> RectF {
        let margin = ((pane.w - 288.0) / 4.0).clamp(16.0, 28.0);
        let w = MAX_COLUMN_W.min((pane.w - 2.0 * margin).max(0.0));
        let h = input_height(w) + ACTION_H + if stacked(w) { NOTE_ROW } else { 0.0 };
        let top = pane.y + ((pane.h - HEADER_H - h) * 0.45).max(0.0);
        rect(pane.x + (pane.w - w) / 2.0, top + HEADER_H, w, h)
    }

    /// Places the view in the pane, measuring its controls in their actual type styles.
    #[must_use]
    pub fn compute(
        pane: RectF,
        session: &NewSessionModel,
        canvas: &mut dyn Canvas,
    ) -> NewSessionLayout {
        let prompt = Self::prompt_in(pane);
        let (left, width) = (prompt.x, prompt.w);
        let right = left + width;
        let top = prompt.y - HEADER_H;
        let column = rect(left, top, width, HEADER_H + prompt.h);
        let open_w = (canvas.measure(OPEN_TERMINAL, TextStyle::BodySemi) + TERMINAL_W + 2.0 * PAD)
            .min(width);
        let open_terminal = rect(right - open_w, top, open_w, ROW_H);
        let room = (open_terminal.x - GAP - left).max(0.0);
        let indent = Self::gutter(width);
        let name = match folder_parts(session) {
            Some((path, project)) => {
                canvas.measure(path, TextStyle::Body) + canvas.measure(project, TextStyle::BodySemi)
            }
            None => canvas.measure(&session.folder, TextStyle::Body),
        };
        let folder = rect(left, top, (indent + name + PAD).min(room), ROW_H);
        let branch = session.branch.as_deref().and_then(|b| {
            let x = left + folder.w + GAP;
            let width =
                (canvas.measure(b, TextStyle::Small) + BRANCH_MARK).min(open_terminal.x - GAP - x);
            (width >= 40.0).then(|| rect(x, top, width, ROW_H))
        });

        let send = rect(
            (right - SEND - 2.0).max(left),
            prompt.y + prompt.h - f32::midpoint(ACTION_H, SEND),
            SEND.min(width),
            SEND,
        );

        // Keep the actions on the same baseline. On small panes the note and send move below.
        let controls_y = prompt.y + input_height(width) + (ACTION_H - ROW_H) / 2.0;
        let start = if stacked(width) {
            left
        } else {
            left + indent - PAD
        };
        let end = if stacked(width) {
            right
        } else {
            send.x - NOTE_SPACE
        };
        let agent_w = canvas.measure(session.agent_name(), TextStyle::BodyMed) + SELECTOR_CHROME;
        let agent = rect(start, controls_y, agent_w.min(end - start), ROW_H);
        let model_w = canvas.measure(MODEL, TextStyle::Body) + 2.0 * PAD;
        let perm_w = canvas.measure(session.permissions.label(), TextStyle::Body)
            + SELECTOR_CHROME
            + SHIELD_W;
        let remaining = end - (start + agent_w + GAP);
        let show_model = width >= 350.0 && model_w + GAP + perm_w <= remaining;
        let show_perm = perm_w <= remaining;
        let hidden = rect(right, controls_y, 0.0, 0.0);
        let mut x = start + agent.w + GAP;
        let model = if show_model {
            let r = rect(x, controls_y, model_w, ROW_H);
            x += model_w + GAP;
            r
        } else {
            hidden
        };
        let permissions = if show_perm {
            rect(x, controls_y, perm_w, ROW_H)
        } else {
            hidden
        };

        let menu = match session.menu {
            None => Vec::new(),
            Some(Menu::Agent) => rows(pane, column, agent, session.agents.len().max(1)),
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

    /// The shared left edge of the path, first character and desktop controls.
    fn gutter(w: f32) -> f32 {
        if w < COMPACT_W { 48.0 } else { 58.0 }
    }

    pub(super) fn indent(&self) -> f32 {
        Self::gutter(self.column.w)
    }

    pub(super) fn logo_size(&self) -> f32 {
        if self.column.w < COMPACT_W {
            34.0
        } else {
            40.0
        }
    }

    pub(super) fn input(&self, has_logo: bool) -> (RectF, TextStyle) {
        let indent = if has_logo { self.indent() } else { 0.0 };
        let p = self.prompt;
        let style = prompt_style(p.w);
        let height = FieldLayout::line_height(style) * 3.0;
        let y = p.y + (input_height(p.w) - height) / 2.0;
        (
            rect(p.x + indent, y, (p.w - indent).max(0.0), height),
            style,
        )
    }

    /// The hint is left-aligned when it has a row of its own.
    pub(super) fn note(&self) -> RectF {
        let last = if self.permissions.w > 0.0 {
            self.permissions
        } else {
            self.agent
        };
        let x = if stacked(self.column.w) {
            self.column.x
        } else {
            last.x + last.w + GAP
        };
        rect(
            x,
            self.send.y,
            (self.send.x - 14.0 - x).max(0.0),
            self.send.h,
        )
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

/// Emphasise the project only when it is the final component of the displayed folder.
pub(super) fn folder_parts(m: &NewSessionModel) -> Option<(&str, &str)> {
    let path = m.folder.strip_suffix(&m.project)?;
    (!m.project.is_empty() && path.ends_with(['/', '\\'])).then_some((path, &m.project))
}
