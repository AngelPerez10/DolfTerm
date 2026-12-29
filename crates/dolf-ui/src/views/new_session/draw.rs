//! The new session view, with a single agent mark beside the prompt.

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};

use super::layout::{PAD, SELECTOR_CHROME, SHIELD_W, TERMINAL_W, folder_parts};
use super::menu::{Menu, draw_menu};
use super::{
    LOGO, MODEL, NewSessionHit, NewSessionLayout, NewSessionModel, OPEN_TERMINAL, OnEnter,
    Permissions, PromptState, rect,
};
use crate::chrome::draw::{branch_label, glyph};
use crate::chrome::theme::{
    BAR_BORDER, DISABLED, GLYPH_DOWN, GLYPH_FOLDER, ICON, LABEL, LIMIT_HIGH, SESSION_ACTIVE,
    SESSION_TEXT, SURFACE_1, SURFACE_2, SURFACE_3, TEXT, TEXT_SECONDARY,
};
use crate::text_field::{FieldLayout, FieldPaint, FieldView};

const BTN_RADIUS: f32 = 8.0;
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

/// A quiet project path and an unboxed terminal action.
fn draw_top_row(canvas: &mut dyn Canvas, layout: &NewSessionLayout, model: &NewSessionModel) {
    let folder = layout.folder;
    if lit(model, NewSessionHit::Folder) {
        canvas.fill_round_rect(folder, BTN_RADIUS, SURFACE_2);
    }
    if folder.w >= layout.logo_size() {
        let icon = rect(
            folder.x + (layout.logo_size() - LOGO) / 2.0,
            folder.y,
            LOGO,
            folder.h,
        );
        glyph(canvas, icon, GLYPH_FOLDER, TextStyle::GlyphLarge, ICON);
    }
    let mut path = rect(
        folder.x + layout.indent(),
        folder.y,
        (folder.w - layout.indent() - PAD).max(0.0),
        folder.h,
    );
    if let Some((prefix, project)) = folder_parts(model) {
        let name_w = canvas.measure(project, TextStyle::BodySemi).min(path.w);
        path.w -= name_w;
        canvas.text(path, prefix, TextStyle::Body, ICON, Align::Start);
        let name = rect(path.x + path.w, path.y, name_w, path.h);
        canvas.text(
            name,
            project,
            TextStyle::BodySemi,
            SESSION_TEXT,
            Align::Start,
        );
    } else {
        canvas.text(
            path,
            &model.folder,
            TextStyle::Body,
            SESSION_TEXT,
            Align::Start,
        );
    }

    if let (Some(bounds), Some(branch)) = (layout.branch, model.branch.as_deref()) {
        let x = bounds.x - PAD;
        let y = bounds.y + bounds.h / 2.0;
        canvas.fill_rect(rect(x, y - 7.0, 1.0, 14.0), BAR_BORDER);
        branch_label(canvas, bounds, branch);
    }

    let bounds = layout.open_terminal;
    if lit(model, NewSessionHit::OpenTerminal) {
        canvas.fill_round_rect(bounds, BTN_RADIUS, SURFACE_2);
    }
    if bounds.w >= TERMINAL_W + PAD * 2.0 {
        let x = bounds.x + PAD;
        let y = bounds.y + bounds.h / 2.0;
        canvas.stroke_round_rect(rect(x, y - 6.0, 15.0, 12.0), 2.5, 1.4, LABEL);
        canvas.line((x + 3.5, y - 2.5), (x + 6.0, y), 1.3, LABEL);
        canvas.line((x + 3.5, y + 2.5), (x + 6.0, y), 1.3, LABEL);
        canvas.line((x + 8.0, y + 2.5), (x + 11.5, y + 2.5), 1.3, LABEL);
        let label = rect(
            x + TERMINAL_W,
            bounds.y,
            bounds.w - TERMINAL_W - PAD * 2.0,
            bounds.h,
        );
        canvas.text(
            label,
            OPEN_TERMINAL,
            TextStyle::BodySemi,
            SESSION_TEXT,
            Align::Start,
        );
    }
}

/// Wrap at a word boundary, keeping the project together whenever it fits on the next line.
fn split_hint<'a>(
    c: &mut dyn Canvas,
    text: &'a str,
    style: TextStyle,
    width: f32,
) -> (&'a str, &'a str) {
    if c.measure(text, style) <= width {
        return (text, "");
    }
    let middle = text.len() / 2;
    let split = text
        .match_indices(' ')
        .map(|(i, _)| i)
        .min_by_key(|i| i.abs_diff(middle));
    if let Some(i) = split {
        let (first, second) = (&text[..i], &text[i + 1..]);
        if c.measure(first, style) <= width && c.measure(second, style) <= width {
            return (first, second);
        }
    }
    text.rmatch_indices(' ')
        .find(|(i, _)| c.measure(&text[..*i], style) <= width)
        .map_or((text, ""), |(i, _)| (&text[..i], &text[i + 1..]))
}

fn draw_prompt(
    c: &mut dyn Canvas,
    l: &NewSessionLayout,
    m: &NewSessionModel,
    prompt: &FieldView<'_>,
) -> FieldLayout {
    let logo = m
        .selected
        .and_then(|i| m.agents.get(i))
        .filter(|_| l.prompt.w >= l.indent());
    let (input, style) = l.input(logo.is_some());
    let mut laid = FieldLayout::compute(c, prompt.field, input, style, prompt.last);
    let empty = prompt.field.is_empty() && prompt.field.composition().is_none();
    let hint = if empty {
        m.placeholder()
    } else {
        String::new()
    };
    let space = (input.w - 4.0).max(0.0);
    let (first, second) = if empty {
        split_hint(c, &hint, style, space)
    } else {
        ("", "")
    };
    let row = laid.center_rows(if second.is_empty() { 1 } else { 2 });
    if let Some((_, id)) = logo {
        let side = l.logo_size();
        c.logo(
            *id,
            rect(l.prompt.x, row.y + (row.h - side) / 2.0, side, side),
        );
    }
    if empty {
        let mut at = rect(row.x + 4.0, row.y, space, row.h);
        c.text(at, first, style, ICON, Align::Start);
        if !second.is_empty() {
            at.y += row.h;
            c.text(at, second, style, ICON, Align::Start);
        }
    }
    laid.draw(
        c,
        &FieldPaint {
            placeholder: "",
            text: TEXT,
            focused: prompt.focused,
        },
    );
    draw_note(c, l, m);
    draw_send(c, l.send, m);
    laid
}

/// The keycap is a separate text run so the gap does not depend on a font's space width.
fn draw_note(canvas: &mut dyn Canvas, layout: &NewSessionLayout, model: &NewSessionModel) {
    let area = layout.note();
    let note = model.note();
    let color = match model.on_enter() {
        OnEnter::StartAgent if model.permissions == Permissions::Full => LIMIT_HIGH,
        _ => ICON,
    };
    let style = TextStyle::Small;
    let stacked = layout.send.y > layout.agent.y + layout.agent.h;
    let align = if stacked { Align::Start } else { Align::End };
    if let Some(("Enter", caption)) = note.split_once(' ') {
        let cap_w = canvas.measure("Enter", style) + 12.0;
        let caption_w = canvas.measure(caption, style);
        let width = cap_w + 8.0 + caption_w;
        if width <= area.w {
            let x = if stacked {
                area.x
            } else {
                area.x + area.w - width
            };
            let key = rect(x, area.y + (area.h - 22.0) / 2.0, cap_w, 22.0);
            canvas.fill_round_rect(key, 5.0, SURFACE_2);
            canvas.stroke_round_rect(key, 5.0, 1.0, BAR_BORDER);
            canvas.text(key, "Enter", style, color, Align::Center);
            let label = rect(x + cap_w + 8.0, area.y, caption_w, area.h);
            canvas.text(label, caption, style, color, Align::Start);
            return;
        }
    }
    let (first, second) = split_hint(canvas, &note, style, area.w);
    if second.is_empty() {
        canvas.text(area, first, style, color, align);
    } else {
        canvas.text(
            rect(area.x, area.y, area.w, 18.0),
            first,
            style,
            color,
            align,
        );
        canvas.text(
            rect(area.x, area.y + 18.0, area.w, 18.0),
            second,
            style,
            color,
            align,
        );
    }
}

/// The button that starts the agent: bright when there is something to ask.
fn draw_send(c: &mut dyn Canvas, r: RectF, m: &NewSessionModel) {
    let (fill, arrow) = match (
        m.can_start,
        m.prompt != PromptState::Empty || lit(m, NewSessionHit::Send),
    ) {
        (true, true) => (TEXT, SURFACE_1),
        (true, false) => (SESSION_ACTIVE, TEXT),
        (false, _) => (SURFACE_2, DISABLED),
    };
    c.fill_round_rect(r, 10.0, fill);
    glyph(c, r, GLYPH_SEND, TextStyle::GlyphLarge, arrow);
}

/// Flat selectors share a baseline. Only an active or hovered control has a background.
fn draw_bottom_row(c: &mut dyn Canvas, l: &NewSessionLayout, m: &NewSessionModel) {
    let agent_hot = lit(m, NewSessionHit::AgentSelector) || m.menu == Some(Menu::Agent);
    if agent_hot {
        c.fill_round_rect(l.agent, BTN_RADIUS, SURFACE_3);
    }
    draw_selected(c, l.agent, m.agent_name(), TextStyle::BodyMed, TEXT);
    if l.model.w > 0.0 {
        c.text(
            l.model,
            MODEL,
            TextStyle::Body,
            TEXT_SECONDARY,
            Align::Center,
        );
    }
    let mut r = l.permissions;
    if r.w > 0.0 {
        if lit(m, NewSessionHit::PermissionsSelector) || m.menu == Some(Menu::Permissions) {
            c.fill_round_rect(r, BTN_RADIUS, SURFACE_3);
        }
        let color = match m.permissions {
            Permissions::Full => LIMIT_HIGH,
            Permissions::Ask | Permissions::Settings => SESSION_TEXT,
        };
        draw_shield(c, r.x + PAD + 7.0, r.y + r.h / 2.0, color);
        r.x += SHIELD_W;
        r.w -= SHIELD_W;
        draw_selected(c, r, m.permissions.label(), TextStyle::Body, color);
    }
}

fn draw_shield(c: &mut dyn Canvas, x: f32, y: f32, color: Color) {
    let edge = [
        (0.0, -7.0),
        (6.0, -4.5),
        (6.0, 0.0),
        (4.5, 3.5),
        (0.0, 7.0),
        (-4.5, 3.5),
        (-6.0, 0.0),
        (-6.0, -4.5),
        (0.0, -7.0),
    ];
    for pair in edge.windows(2) {
        let (start, end) = (pair[0], pair[1]);
        c.line(
            (x + start.0, y + start.1),
            (x + end.0, y + end.1),
            1.2,
            color,
        );
    }
    c.line((x - 2.6, y), (x - 0.8, y + 1.8), 1.3, color);
    c.line((x - 0.8, y + 1.8), (x + 2.7, y - 1.8), 1.3, color);
}

fn draw_selected(c: &mut dyn Canvas, r: RectF, label: &str, style: TextStyle, color: Color) {
    let width = r.w - SELECTOR_CHROME;
    if width < 0.0 {
        return;
    }
    c.text(
        rect(r.x + PAD, r.y, width, r.h),
        label,
        style,
        color,
        Align::Start,
    );
    let chevron = rect(r.x + PAD + width + 6.0, r.y, 12.0, r.h);
    glyph(c, chevron, GLYPH_DOWN, TextStyle::Glyph, ICON);
}
