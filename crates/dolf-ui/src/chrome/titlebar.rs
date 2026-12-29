//! Drawing the title bar: sidebar button, tabs, new-tab button, Agent usage and caption buttons.
//!
//! Tab titles are drawn trimmed with "…" to the width left for them and are never logged (S17).

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};
use dolf_window::CaptionButton;

use super::draw::{centered_square, glyph, hline, shell_caption, vline};
use super::layout::close_shown;
use super::theme::{
    ACCENT, AFTER_TOGGLE_X, BELL_DOT, CAPTION_HOVER, CAPTION_UNFOCUSED, CLOSE_GLYPH_HOVER,
    CLOSE_HOVER, GLYPH_ADD, GLYPH_CHART, GLYPH_CLOSE, GLYPH_MAXIMIZE, GLYPH_MINIMIZE,
    GLYPH_RESTORE, GLYPH_SIDEBAR, HAIRLINE, ICON, ICON_RADIUS, LABEL, PLUS_HOVER, RIGHT_GAP,
    SIDEBAR_W, SURFACE_1, SURFACE_2, SURFACE_3, TAB_ACTIVE, TAB_CLOSE_RADIUS, TAB_HOVER, TAB_LOGO,
    TAB_LOGO_X, TAB_TITLE_X, TEXT, TITLE_BAR_H, USAGE_ACTIVE_BG, USAGE_ACTIVE_GLYPH,
};
use super::{ChromeHit, ChromeLayout, ChromeState, TabKind};

/// The text a tab shows for `title`: the title itself or, when it is empty or blank, the
/// `fallback` (the name of the shell executable, such as `cmd`).
#[must_use]
pub fn tab_label<'a>(title: &'a str, fallback: &'a str) -> &'a str {
    if title.trim().is_empty() {
        fallback
    } else {
        title
    }
}

/// Draws the title bar of `l` in the state `s`.
///
/// The Agent usage icon is highlighted while its view is active, and filled on hover. A caption button shows its hover fill (and a brighter glyph) while it
/// is under the pointer; pressing does not change its look.
pub fn draw_title_bar(c: &mut dyn Canvas, l: &ChromeLayout, s: &ChromeState) {
    c.fill_rect(l.title_bar, SURFACE_1);

    if s.hover == Some(ChromeHit::SidebarToggle) {
        c.fill_round_rect(l.sidebar_toggle, ICON_RADIUS, SURFACE_2);
    }
    glyph(
        c,
        l.sidebar_toggle,
        GLYPH_SIDEBAR,
        TextStyle::GlyphLarge,
        ICON,
    );
    if s.sidebar_open {
        let label = RectF {
            x: AFTER_TOGGLE_X,
            y: 0.0,
            w: (SIDEBAR_W - AFTER_TOGGLE_X - RIGHT_GAP).max(0.0),
            h: TITLE_BAR_H,
        };
        c.text(label, "DolfTerm", TextStyle::BodySemi, LABEL, Align::Start);
    }

    let dragged = s
        .dragged_x
        .and_then(|x| Some((l.slot_of(s.active, s.active)?, x)));
    for slot in 0..l.tabs.len() {
        if dragged.is_none_or(|(of, _)| of != slot) {
            draw_tab(c, l, s, slot, 0.0);
        }
    }
    // Over the others.
    if let Some((slot, x)) = dragged {
        draw_tab(c, l, s, slot, x - l.tabs[slot].x);
    }

    if s.hover == Some(ChromeHit::NewTab) {
        c.fill_round_rect(
            centered_square(l.new_tab, PLUS_HOVER),
            ICON_RADIUS,
            SURFACE_2,
        );
    }
    glyph(c, l.new_tab, GLYPH_ADD, TextStyle::GlyphLarge, ICON);

    let usage = l.usage;
    let (fill, fg) = if s.usage_active {
        (Some(USAGE_ACTIVE_BG), USAGE_ACTIVE_GLYPH)
    } else if s.hover == Some(ChromeHit::Usage) {
        (Some(SURFACE_2), TEXT)
    } else {
        (None, ICON)
    };
    if let Some(fill) = fill {
        c.fill_round_rect(usage, ICON_RADIUS, fill);
    }
    glyph(c, usage, GLYPH_CHART, TextStyle::GlyphLarge, fg);

    draw_caption_buttons(c, l, s);

    // The hairline stops at the caption buttons, so their hover fills are full height.
    hline(c, 0.0, l.caption[0].x, TITLE_BAR_H - 1.0, HAIRLINE);
    if s.sidebar_open {
        vline(c, SIDEBAR_W, 0.0, TITLE_BAR_H, HAIRLINE);
    }
}

/// One tab slot, moved `dx` to the right: fill, logo, bell dot, title, close glyph and the
/// separator after it.
fn draw_tab(c: &mut dyn Canvas, l: &ChromeLayout, s: &ChromeState, slot: usize, dx: f32) {
    let tab = l.tab_in_slot(slot, s.active);
    let (Some(view), Some(&rect), Some(&close)) =
        (s.tabs.get(tab), l.tabs.get(slot), l.tab_close.get(slot))
    else {
        return;
    };
    let moved = |r: RectF| RectF { x: r.x + dx, ..r };
    let (rect, close) = (moved(rect), moved(close));
    let active = tab == s.active;
    let hovered = matches!(s.hover, Some(ChromeHit::Tab(i) | ChromeHit::TabClose(i)) if i == tab);
    // The fill leaves the bottom hairline visible.
    let fill = RectF {
        h: rect.h - 1.0,
        ..rect
    };
    if active {
        c.fill_rect(fill, TAB_ACTIVE);
        let y = rect.y + rect.h - 2.0;
        c.line((rect.x + 1.0, y), (rect.x + rect.w - 1.0, y), 2.0, TEXT);
    } else if hovered {
        c.fill_rect(fill, TAB_HOVER);
    }
    let fg = if active { TEXT } else { ICON };

    let icon = RectF {
        x: rect.x + TAB_LOGO_X,
        y: (TITLE_BAR_H - TAB_LOGO) / 2.0,
        w: TAB_LOGO,
        h: TAB_LOGO,
    };
    match view.kind {
        TabKind::Terminal => {
            c.logo(view.logo, icon);
            if view.logo != dolf_render::LogoId::Terminal
                && let Some(row) = s
                    .sidebar
                    .rows
                    .iter()
                    .find(|row| row.tab == tab && row.focused && row.logo == view.logo)
            {
                let bg = if active {
                    TAB_ACTIVE
                } else if hovered {
                    TAB_HOVER
                } else {
                    SURFACE_1
                };
                super::sidebar::draw_badge(c, icon, row.status, bg);
            }
        }
        TabKind::NewSession => glyph(c, icon, GLYPH_ADD, TextStyle::GlyphLarge, fg),
        TabKind::Usage => glyph(c, icon, GLYPH_CHART, TextStyle::GlyphLarge, fg),
    }
    let mut text_x = rect.x + TAB_TITLE_X;
    if view.bell {
        let dot = RectF {
            x: text_x,
            y: (TITLE_BAR_H - BELL_DOT) / 2.0,
            w: BELL_DOT,
            h: BELL_DOT,
        };
        c.fill_round_rect(dot, BELL_DOT / 2.0, ACCENT);
        text_x += 2.0 * BELL_DOT;
    }
    // The title ends where the close square starts, whether or not it is shown, so it does not
    // move when the pointer enters the tab.
    let title = RectF {
        x: text_x,
        y: 0.0,
        w: (close.x - text_x).max(0.0),
        h: TITLE_BAR_H,
    };
    let caption = if view.kind == TabKind::Terminal && view.logo == dolf_render::LogoId::Terminal {
        shell_caption(&view.title)
    } else {
        &view.title
    };
    c.text(title, caption, TextStyle::Body, fg, Align::Start);

    if close_shown(s, tab) {
        if s.hover == Some(ChromeHit::TabClose(tab)) {
            c.fill_round_rect(close, TAB_CLOSE_RADIUS, SURFACE_3);
        }
        glyph(c, close, GLYPH_CLOSE, TextStyle::Glyph, fg);
    }
    let inset = if active { 0.0 } else { 13.0 };
    vline(c, rect.x + rect.w, inset, TITLE_BAR_H - inset, HAIRLINE);
    if dx != 0.0 {
        // Its place has no line on this side.
        vline(c, rect.x - 1.0, inset, TITLE_BAR_H - inset, HAIRLINE);
    }
}

/// Minimise, maximise (or restore) and close.
fn draw_caption_buttons(c: &mut dyn Canvas, l: &ChromeLayout, s: &ChromeState) {
    let maximize = if s.maximized {
        GLYPH_RESTORE
    } else {
        GLYPH_MAXIMIZE
    };
    let buttons = [
        (CaptionButton::Minimize, GLYPH_MINIMIZE),
        (CaptionButton::Maximize, maximize),
        (CaptionButton::Close, GLYPH_CLOSE),
    ];
    // Idle glyphs are icons like the rest of the bar; the hovered one brightens to text.
    let idle = if s.focused { ICON } else { CAPTION_UNFOCUSED };
    for (r, (button, g)) in l.caption.iter().zip(buttons) {
        let hot = s.hover == Some(ChromeHit::Caption(button));
        let color: Color = match (hot, button) {
            (true, CaptionButton::Close) => {
                c.fill_rect(*r, CLOSE_HOVER);
                CLOSE_GLYPH_HOVER
            }
            (true, _) => {
                c.fill_rect(*r, CAPTION_HOVER);
                TEXT
            }
            (false, _) => idle,
        };
        glyph(c, *r, g, TextStyle::Glyph, color);
    }
}

#[cfg(test)]
mod tests;
