//! Drawing the view.

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};

use super::layout::{AGENT_CHROME_W, SELECTOR_CHROME_W};
use super::menu::{Menu, draw_menu};
use super::{
    LOGO, NewSessionHit, NewSessionLayout, NewSessionModel, OnEnter, PROMPT_PAD, Permissions,
    PromptState, ROW_H, rect,
};
use crate::chrome::draw::glyph;
use crate::chrome::theme::{
    DISABLED, GLYPH_DOWN, LIMIT_HIGH, OPEN_HOVER, SEARCH_BORDER, SURFACE_1, SURFACE_2, SURFACE_3,
    TEXT, TEXT_SECONDARY,
};
use crate::text_field::{FieldLayout, FieldView};

const BTN_RADIUS: f32 = 8.0;
const CHIP_RADIUS: f32 = 6.0;
const PROMPT_RADIUS: f32 = 10.0;
/// Height of the prompt's text: three lines, over the logo and the note.
const PROMPT_TEXT_H: f32 = 54.0;
const GLYPH_FOLDER: char = '\u{E8B7}';
/// An arrow up.
const GLYPH_SEND: char = '\u{E74A}';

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
    draw_menu(c, &l.menu, m);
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
            TextStyle::Glyph,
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

/// The prompt box: its text, the agent's logo, what Enter does and the button that starts the
/// agent.
fn draw_prompt(
    c: &mut dyn Canvas,
    l: &NewSessionLayout,
    m: &NewSessionModel,
    prompt: &FieldView<'_>,
) -> FieldLayout {
    c.fill_round_rect(l.prompt, PROMPT_RADIUS, SURFACE_1);
    c.stroke_round_rect(l.prompt, PROMPT_RADIUS, 1.0, SEARCH_BORDER);
    let inner = l.prompt.inset(PROMPT_PAD);
    let laid = prompt.draw(
        c,
        rect(inner.x, inner.y, inner.w, PROMPT_TEXT_H),
        TextStyle::Body,
        &format!("What should we build in {}?", m.project),
    );
    let row_y = l.send.y + (l.send.h - LOGO) / 2.0;
    if let Some((_, logo)) = m.selected.and_then(|i| m.agents.get(i))
        && inner.w >= LOGO
    {
        c.logo(*logo, rect(inner.x, row_y, LOGO, LOGO));
    }
    let note_x = inner.x + LOGO + 8.0;
    let note_color = match m.on_enter() {
        OnEnter::StartAgent if m.permissions == Permissions::Full => LIMIT_HIGH,
        _ => TEXT_SECONDARY,
    };
    c.text(
        rect(note_x, row_y, (l.send.x - 8.0 - note_x).max(0.0), LOGO),
        &m.note(),
        TextStyle::Tiny,
        note_color,
        Align::End,
    );
    draw_send(c, l.send, m);
    laid
}

/// The button that starts the agent: bright when there is something to ask.
fn draw_send(c: &mut dyn Canvas, r: RectF, m: &NewSessionModel) {
    let (fill, arrow) = match (
        m.can_start,
        m.prompt != PromptState::Empty || lit(m, NewSessionHit::Send),
    ) {
        (true, true) => (TEXT, SURFACE_1),
        (true, false) => (SURFACE_3, TEXT),
        (false, _) => (SURFACE_2, DISABLED),
    };
    c.fill_round_rect(r, BTN_RADIUS, fill);
    glyph(c, r, GLYPH_SEND, TextStyle::Glyph, arrow);
}

/// Agent and permissions selectors, and the disabled model selector.
fn draw_bottom_row(c: &mut dyn Canvas, l: &NewSessionLayout, m: &NewSessionModel) {
    let open = |menu| m.menu == Some(menu);
    if lit(m, NewSessionHit::AgentSelector) || open(Menu::Agent) {
        c.fill_round_rect(l.agent, BTN_RADIUS, SURFACE_2);
    }
    let x = l.agent.x + 10.0;
    if let Some((_, logo)) = m.selected.and_then(|i| m.agents.get(i))
        && l.agent.w >= 10.0 + LOGO
    {
        c.logo(*logo, rect(x, l.agent.y + (ROW_H - LOGO) / 2.0, LOGO, LOGO));
    }
    let room = l.agent.w - AGENT_CHROME_W;
    draw_selected(c, (x + LOGO + 6.0, l.agent.y), room, m.agent_name(), TEXT);
    if l.model.w > 0.0 {
        c.text(l.model, "Default", TextStyle::Body, DISABLED, Align::Center);
    }
    if l.permissions.w > 0.0 {
        if lit(m, NewSessionHit::PermissionsSelector) || open(Menu::Permissions) {
            c.fill_round_rect(l.permissions, BTN_RADIUS, SURFACE_2);
        }
        let color = match m.permissions {
            Permissions::Full => LIMIT_HIGH,
            Permissions::Ask | Permissions::Settings => TEXT,
        };
        let at = (l.permissions.x + 10.0, l.permissions.y);
        let room = l.permissions.w - SELECTOR_CHROME_W;
        draw_selected(c, at, room, m.permissions.label(), color);
    }
}

/// What a selector shows, at `at` and in `room` wide, and the chevron after it. Nothing if there
/// is no room for the chevron.
fn draw_selected(c: &mut dyn Canvas, at: (f32, f32), room: f32, label: &str, color: Color) {
    if room < 0.0 {
        return;
    }
    let width = c.measure(label, TextStyle::Body).min(room);
    if width > 0.0 {
        let place = rect(at.0, at.1, width, ROW_H);
        c.text(place, label, TextStyle::Body, color, Align::Start);
    }
    let chevron = rect(at.0 + width + 6.0, at.1, 12.0, ROW_H);
    glyph(c, chevron, GLYPH_DOWN, TextStyle::Glyph, TEXT_SECONDARY);
}
