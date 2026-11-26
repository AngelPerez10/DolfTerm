//! The New session view: folder, branch, prompt (not editable yet, E8), agent picker and the
//! disabled model and permission selectors. Everything is in DIPs and tested with a recording
//! canvas. Folder names and branches are drawn, never logged (D24).

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use crate::chrome::theme::{
    DISABLED, ICON_RADIUS, OPEN_HOVER, ROW_HOVER, SEARCH_BORDER, SURFACE_1, SURFACE_2, SURFACE_3,
    TEXT, TEXT_SECONDARY, TOOLTIP_BG, TOOLTIP_STROKE,
};

const MAX_COLUMN_W: f32 = 720.0;
const SIDE_MARGIN: f32 = 32.0;
const ROW_H: f32 = 32.0;
const GAP: f32 = 12.0;
const PROMPT_H: f32 = 120.0;
const PROMPT_PAD: f32 = 14.0;
const MENU_ROW_H: f32 = 32.0;
/// Space between the agent menu and its selector, and between the menu and the pane's edges.
const MENU_GAP: f32 = 4.0;
const LOGO: f32 = 16.0;
const BTN_RADIUS: f32 = 8.0;
const CHIP_RADIUS: f32 = 6.0;
const PROMPT_RADIUS: f32 = 10.0;
/// Width of the agent selector besides the name: padding, logo, gaps and chevron.
const AGENT_CHROME_W: f32 = 10.0 + LOGO + 6.0 + 6.0 + 12.0 + 10.0;
const GLYPH_FOLDER: char = '\u{E8B7}';
const GLYPH_CHEVRON: char = '\u{E70D}';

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
    /// Places the view in `pane`; `c` measures the text.
    #[must_use]
    pub fn compute(pane: RectF, m: &NewSessionModel, c: &mut dyn Canvas) -> NewSessionLayout {
        let col_w = MAX_COLUMN_W.min((pane.w - 2.0 * SIDE_MARGIN).max(0.0));
        let left = pane.x + (pane.w - col_w) / 2.0;
        let top = pane.y + 48.0_f32.max((pane.h - 260.0) / 3.0);
        let prompt_y = top + ROW_H + GAP;
        let bottom_y = prompt_y + PROMPT_H + GAP;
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
            prompt: rect(left, prompt_y, col_w, PROMPT_H),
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

fn glyph(c: &mut dyn Canvas, r: RectF, g: char, color: Color) {
    let mut buf = [0u8; 4];
    c.text(
        r,
        g.encode_utf8(&mut buf),
        TextStyle::Glyph,
        color,
        Align::Center,
    );
}

fn lit(m: &NewSessionModel, h: NewSessionHit) -> bool {
    m.hover == Some(h) || m.pressed == Some(h)
}

/// Draws the view.
pub fn draw_new_session(c: &mut dyn Canvas, l: &NewSessionLayout, m: &NewSessionModel) {
    draw_top_row(c, l, m);
    draw_prompt(c, l, m);
    draw_bottom_row(c, l, m);
    draw_menu(c, l, m);
}

/// Folder button, branch chip and Open terminal.
fn draw_top_row(c: &mut dyn Canvas, l: &NewSessionLayout, m: &NewSessionModel) {
    // Folder button.
    if lit(m, NewSessionHit::Folder) {
        c.fill_round_rect(l.folder, BTN_RADIUS, SURFACE_2);
    }
    if l.folder.w >= 8.0 + LOGO + 6.0 + 8.0 {
        glyph(
            c,
            rect(l.folder.x + 8.0, l.folder.y, LOGO, l.folder.h),
            GLYPH_FOLDER,
            TEXT_SECONDARY,
        );
    }
    let tx = l.folder.x + 8.0 + LOGO + 6.0;
    let tw = (l.folder.w - (tx - l.folder.x) - 8.0).max(0.0);
    c.text(
        rect(tx, l.folder.y, tw, l.folder.h),
        &m.folder,
        TextStyle::Body,
        TEXT,
        Align::Start,
    );

    // Branch chip.
    if let (Some(r), Some(b)) = (l.branch, m.branch.as_deref()) {
        c.fill_round_rect(r, CHIP_RADIUS, SURFACE_2);
        c.text(r, b, TextStyle::Small, TEXT_SECONDARY, Align::Center);
    }

    // Open terminal.
    let open_fill = if lit(m, NewSessionHit::OpenTerminal) {
        OPEN_HOVER
    } else {
        SURFACE_3
    };
    c.fill_round_rect(l.open_terminal, BTN_RADIUS, open_fill);
    c.text(
        l.open_terminal,
        "Open terminal",
        TextStyle::BodySemi,
        TEXT,
        Align::Center,
    );
}

/// The prompt box (not editable until 3.3b).
fn draw_prompt(c: &mut dyn Canvas, l: &NewSessionLayout, m: &NewSessionModel) {
    let chosen = m.selected.and_then(|i| m.agents.get(i));
    c.fill_round_rect(l.prompt, PROMPT_RADIUS, SURFACE_1);
    c.stroke_round_rect(l.prompt, PROMPT_RADIUS, 1.0, SEARCH_BORDER);
    let inner = l.prompt.inset(PROMPT_PAD);
    c.text(
        rect(inner.x, inner.y, inner.w, 20.0),
        &format!("What should we build in {}?", m.project),
        TextStyle::Body,
        TEXT_SECONDARY,
        Align::Start,
    );
    if let Some((_, logo)) = chosen
        && inner.w >= LOGO
    {
        c.logo(*logo, rect(inner.x, inner.y + inner.h - LOGO, LOGO, LOGO));
    }
    c.text(
        rect(
            inner.x + LOGO + 8.0,
            inner.y + inner.h - 16.0,
            (inner.w - LOGO - 8.0).max(0.0),
            16.0,
        ),
        "Agents arrive in Phase 4",
        TextStyle::Tiny,
        DISABLED,
        Align::End,
    );
}

/// Agent selector and the disabled model and permission selectors.
fn draw_bottom_row(c: &mut dyn Canvas, l: &NewSessionLayout, m: &NewSessionModel) {
    let chosen = m.selected.and_then(|i| m.agents.get(i));
    if lit(m, NewSessionHit::AgentSelector) || m.menu_open {
        c.fill_round_rect(l.agent, BTN_RADIUS, SURFACE_2);
    }
    let mut x = l.agent.x + 10.0;
    if let Some((_, logo)) = chosen
        && l.agent.w >= 10.0 + LOGO
    {
        c.logo(*logo, rect(x, l.agent.y + (ROW_H - LOGO) / 2.0, LOGO, LOGO));
    }
    x += LOGO + 6.0;
    let name = agent_name(m);
    let name_w = c
        .measure(name, TextStyle::Body)
        .min((l.agent.w - AGENT_CHROME_W).max(0.0));
    if name_w > 0.0 {
        c.text(
            rect(x, l.agent.y, name_w, ROW_H),
            name,
            TextStyle::Body,
            TEXT,
            Align::Start,
        );
    }
    if l.agent.w >= AGENT_CHROME_W {
        glyph(
            c,
            rect(x + name_w + 6.0, l.agent.y, 12.0, ROW_H),
            GLYPH_CHEVRON,
            TEXT_SECONDARY,
        );
    }
    if l.model.w > 0.0 {
        c.text(l.model, "Default", TextStyle::Body, DISABLED, Align::Center);
    }
    if l.permissions.w > 0.0 {
        c.text(
            l.permissions,
            "Ask before changes",
            TextStyle::Body,
            DISABLED,
            Align::Center,
        );
    }
}

/// The agent menu, drawn last so it sits on top.
fn draw_menu(c: &mut dyn Canvas, l: &NewSessionLayout, m: &NewSessionModel) {
    if m.menu_open {
        let first = l.menu.first().copied().unwrap_or(l.agent);
        let last = l.menu.last().copied().unwrap_or(first);
        let panel = rect(first.x, first.y, first.w, last.y + last.h - first.y);
        c.fill_round_rect(panel, BTN_RADIUS, TOOLTIP_BG);
        c.stroke_round_rect(panel, BTN_RADIUS, 1.0, TOOLTIP_STROKE);
        if m.agents.is_empty() {
            c.text(
                first,
                "No agents found",
                TextStyle::Body,
                DISABLED,
                Align::Center,
            );
        }
        for (i, ((name, logo), r)) in m.agents.iter().zip(&l.menu).enumerate() {
            if m.hover == Some(NewSessionHit::AgentItem(i)) {
                c.fill_round_rect(r.inset(2.0), ICON_RADIUS, ROW_HOVER);
            }
            c.logo(
                *logo,
                rect(r.x + 10.0, r.y + (r.h - LOGO) / 2.0, LOGO, LOGO),
            );
            let color = if m.selected == Some(i) {
                TEXT
            } else {
                TEXT_SECONDARY
            };
            let nx = r.x + 10.0 + LOGO + 8.0;
            c.text(
                rect(nx, r.y, (r.x + r.w - 10.0 - nx).max(0.0), r.h),
                name,
                TextStyle::Body,
                color,
                Align::Start,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome::recorder::{Op, RecordingCanvas};
    use dolf_render::{LogoId, RectF};

    fn model() -> NewSessionModel {
        NewSessionModel {
            folder: r"C:\dev\DolfTerm".to_owned(),
            project: "DolfTerm".to_owned(),
            branch: None,
            agents: vec![
                ("claude".to_owned(), LogoId::Claude),
                ("codex".to_owned(), LogoId::OpenAi),
            ],
            selected: Some(0),
            menu_open: false,
            hover: None,
            pressed: None,
            focused: true,
        }
    }

    fn pane(w: f32) -> RectF {
        RectF {
            x: 0.0,
            y: 44.0,
            w,
            h: 700.0,
        }
    }

    fn drawn(m: &NewSessionModel, w: f32) -> (NewSessionLayout, RecordingCanvas) {
        let mut c = RecordingCanvas::new(1.0);
        let l = NewSessionLayout::compute(pane(w), m, &mut c);
        draw_new_session(&mut c, &l, m);
        (l, c)
    }

    fn center(r: RectF) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn bottom_row_stays_in_the_column_at_min_width() {
        let mut m = model();
        m.agents = vec![("antigravity".to_owned(), LogoId::Antigravity)];
        m.selected = Some(0);
        m.menu_open = true;
        let (l, _) = drawn(&m, 360.0);
        for r in [l.agent, l.model, l.permissions]
            .into_iter()
            .chain(l.menu.clone())
        {
            assert!(r.x >= l.column.x - 0.01 && r.x + r.w <= l.column.x + l.column.w + 0.01);
        }
        assert!(l.permissions.w == 0.0, "permissions dropped first");
        let closed = NewSessionModel {
            menu_open: false,
            ..m.clone()
        };
        assert_eq!(l.hit(&closed, (l.permissions.x, l.permissions.y)), None);
    }

    #[test]
    fn tiny_pane_draws_nothing_outside() {
        let mut m = model();
        m.branch = Some("main".to_owned());
        m.menu_open = true;
        let (l, _) = drawn(&m, 40.0);
        let p = RectF {
            x: 0.0,
            y: 44.0,
            w: 40.0,
            h: 40.0,
        };
        let mut rects = vec![
            l.column,
            l.folder,
            l.open_terminal,
            l.prompt,
            l.agent,
            l.model,
            l.permissions,
        ];
        rects.extend(l.branch);
        rects.extend(l.menu.clone());
        for r in rects {
            assert!(r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite());
            // Content is taller than a tiny pane, so only the horizontal extent is bounded.
            assert!(r.x >= p.x - 0.01 && r.x + r.w <= p.x + p.w + 0.01, "{r:?}");
        }
    }

    #[test]
    fn placeholder_names_the_project() {
        let (_, c) = drawn(&model(), 1000.0);
        assert!(c.has_text("What should we build in DolfTerm?"));
        assert!(c.has_text("Agents arrive in Phase 4"));
    }

    #[test]
    fn branch_chip_only_when_known() {
        let mut m = model();
        let (l, c) = drawn(&m, 1000.0);
        assert!(l.branch.is_none());
        assert!(!c.has_text("main"));
        m.branch = Some("main".to_owned());
        let (l, c) = drawn(&m, 1000.0);
        assert!(l.branch.is_some());
        assert!(c.has_text("main"));
    }

    #[test]
    fn open_terminal_is_right_aligned_in_the_column() {
        let (l, c) = drawn(&model(), 1000.0);
        assert!((l.open_terminal.x + l.open_terminal.w - (l.column.x + l.column.w)).abs() < 0.01);
        assert!(c.has_text("Open terminal"));
    }

    #[test]
    fn column_is_centered_and_bounded() {
        let mut c = RecordingCanvas::new(1.0);
        let l = NewSessionLayout::compute(pane(1000.0), &model(), &mut c);
        assert!((l.column.w - 720.0).abs() < 0.01);
        assert!((l.column.x - 140.0).abs() < 0.01);
        let l = NewSessionLayout::compute(pane(400.0), &model(), &mut c);
        assert!((l.column.w - 336.0).abs() < 0.01);
        assert!((l.column.x - 32.0).abs() < 0.01);
    }

    #[test]
    fn menu_lists_detected_agents_and_hits_them() {
        let mut m = model();
        m.menu_open = true;
        let (l, _) = drawn(&m, 1000.0);
        assert_eq!(l.menu.len(), 2);
        assert_eq!(
            l.hit(&m, center(l.menu[1])),
            Some(NewSessionHit::AgentItem(1))
        );
        assert_eq!(l.hit(&m, center(l.prompt)), None);
        assert_eq!(
            l.hit(&m, center(l.agent)),
            Some(NewSessionHit::AgentSelector)
        );
        m.menu_open = false;
        assert_eq!(l.hit(&m, center(l.prompt)), Some(NewSessionHit::Prompt));
    }

    fn eight_agents() -> NewSessionModel {
        let mut m = model();
        m.agents = (0..8)
            .map(|i| (format!("agent{i}"), LogoId::Claude))
            .collect();
        m.selected = Some(7);
        m.menu_open = true;
        m
    }

    /// Every menu row lies inside `pane` and answers its own hit.
    fn menu_fits(l: &NewSessionLayout, m: &NewSessionModel, pane: RectF) {
        assert_eq!(l.menu.len(), m.agents.len());
        for (i, r) in l.menu.iter().enumerate() {
            assert!(
                r.y >= pane.y - 0.01 && r.y + r.h <= pane.y + pane.h + 0.01,
                "row {i} {r:?} outside {pane:?}"
            );
            assert_eq!(l.hit(m, center(*r)), Some(NewSessionHit::AgentItem(i)));
        }
    }

    #[test]
    fn agent_menu_stays_in_the_pane_at_the_minimum_height() {
        let m = eight_agents();
        let mut c = RecordingCanvas::new(1.0);
        // The smallest client area is 640 x 400 DIP: a pane of 356 DIP under the title bar.
        let small = RectF {
            x: 0.0,
            y: 44.0,
            w: 640.0,
            h: 356.0,
        };
        let l = NewSessionLayout::compute(small, &m, &mut c);
        menu_fits(&l, &m, small);
        // At 600 DIP it does not fit below the selector, but it does above.
        let mid = RectF { h: 556.0, ..small };
        let l = NewSessionLayout::compute(mid, &m, &mut c);
        menu_fits(&l, &m, mid);
        assert!(l.menu[7].y + l.menu[7].h <= l.agent.y, "opens upward");
        // With room below it opens below, as before.
        let tall = RectF { h: 900.0, ..small };
        let l = NewSessionLayout::compute(tall, &m, &mut c);
        menu_fits(&l, &m, tall);
        assert!(l.menu[0].y >= l.agent.y + l.agent.h, "opens downward");
    }

    #[test]
    fn no_agents_shows_a_disabled_row() {
        let mut m = model();
        m.agents.clear();
        m.selected = None;
        m.menu_open = true;
        let (l, c) = drawn(&m, 1000.0);
        assert!(c.has_text("No agents found"));
        assert_eq!(l.menu.len(), 1);
        assert_eq!(l.hit(&m, center(l.menu[0])), None);
    }

    #[test]
    fn model_and_permissions_never_invent_options() {
        let (l, c) = drawn(&model(), 1000.0);
        assert!(c.has_text("Default"));
        assert!(c.has_text("Ask before changes"));
        for name in ["Opus", "Sonnet", "Haiku", "GPT", "Gemini 2"] {
            assert!(
                !c.ops
                    .iter()
                    .any(|op| matches!(op, Op::Text { s, .. } if s.contains(name)))
            );
        }
        let m = model();
        assert_eq!(l.hit(&m, center(l.model)), Some(NewSessionHit::Model));
        assert_eq!(
            l.hit(&m, center(l.permissions)),
            Some(NewSessionHit::Permissions)
        );
    }

    #[test]
    fn long_folder_is_trimmed_before_the_button() {
        let mut m = model();
        m.folder = format!("C:\\{}", "a".repeat(300));
        let (l, c) = drawn(&m, 1000.0);
        assert!(l.folder.x + l.folder.w <= l.open_terminal.x);
        let text = c
            .ops
            .iter()
            .find_map(|op| match op {
                Op::Text { r, s, .. } if *s == m.folder => Some(*r),
                _ => None,
            })
            .expect("folder text");
        assert!(text.x + text.w <= l.open_terminal.x);
    }

    #[test]
    fn short_folder_and_no_agent_are_drawn_whole() {
        let mut m = model();
        m.folder = "C:/a".to_owned();
        m.selected = None;
        let (_, mut c) = drawn(&m, 1000.0);
        for s in ["C:/a", "No agent", "Open terminal"] {
            let op = c.texts_of(s).next().cloned().expect(s);
            let Op::Text { drawn, style, .. } = op else {
                unreachable!()
            };
            let full = c.measure(s, style);
            assert!((drawn - full).abs() < 0.01, "{s}: drew {drawn} of {full}");
        }
    }
}
