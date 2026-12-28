//! Drawing the view.

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};

use super::{
    AGENT_CHROME_W, NewSessionHit, NewSessionLayout, NewSessionModel, PROMPT_PAD, ROW_H,
    agent_name, rect,
};
use crate::chrome::theme::{
    DISABLED, ICON_RADIUS, OPEN_HOVER, ROW_HOVER, SEARCH_BORDER, SURFACE_1, SURFACE_2, SURFACE_3,
    TEXT, TEXT_SECONDARY, TOOLTIP_BG, TOOLTIP_STROKE,
};
use crate::text_field::{FieldLayout, FieldView};

pub(super) const LOGO: f32 = 16.0;
const BTN_RADIUS: f32 = 8.0;
const CHIP_RADIUS: f32 = 6.0;
const PROMPT_RADIUS: f32 = 10.0;
/// Height of the prompt's text: three lines, over the logo and the note.
const PROMPT_TEXT_H: f32 = 54.0;
const GLYPH_FOLDER: char = '\u{E8B7}';
const GLYPH_CHEVRON: char = '\u{E70D}';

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

/// Draws the view, with the text of `prompt`; returns the layout of that text.
pub fn draw_new_session(
    c: &mut dyn Canvas,
    l: &NewSessionLayout,
    m: &NewSessionModel,
    prompt: &FieldView<'_>,
) -> FieldLayout {
    draw_top_row(c, l, m);
    let laid = draw_prompt(c, l, m, prompt);
    draw_bottom_row(c, l, m);
    draw_menu(c, l, m);
    laid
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

/// The prompt box: its text, the agent's logo and the note that nothing gets it yet.
fn draw_prompt(
    c: &mut dyn Canvas,
    l: &NewSessionLayout,
    m: &NewSessionModel,
    prompt: &FieldView<'_>,
) -> FieldLayout {
    let chosen = m.selected.and_then(|i| m.agents.get(i));
    c.fill_round_rect(l.prompt, PROMPT_RADIUS, SURFACE_1);
    c.stroke_round_rect(l.prompt, PROMPT_RADIUS, 1.0, SEARCH_BORDER);
    let inner = l.prompt.inset(PROMPT_PAD);
    let laid = prompt.draw(
        c,
        rect(inner.x, inner.y, inner.w, PROMPT_TEXT_H),
        TextStyle::Body,
        &format!("What should we build in {}?", m.project),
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
    laid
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
