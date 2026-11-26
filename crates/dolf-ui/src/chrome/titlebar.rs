//! Drawing the title bar: sidebar button, tabs, new-tab button, right icons and caption buttons.
//!
//! Tab titles are drawn trimmed with "…" to the width left for them and are never logged (S17).

use dolf_render::{Align, Canvas, Color, RectF, TextStyle};
use dolf_window::CaptionButton;

use super::draw::{centered_square, glyph, hline, vline};
use super::layout::close_shown;
use super::theme::{
    ACCENT, AFTER_TOGGLE_X, BELL_DOT, BG, CAPTION_HOVER, CAPTION_UNFOCUSED, CLOSE_GLYPH_HOVER,
    CLOSE_HOVER, DISABLED, GLYPH_ADD, GLYPH_CHART, GLYPH_CLOSE, GLYPH_GLOBE, GLYPH_MAXIMIZE,
    GLYPH_MINIMIZE, GLYPH_PULSE, GLYPH_RESTORE, GLYPH_SIDEBAR, HAIRLINE, ICON, ICON_RADIUS, LABEL,
    PLUS_HOVER, RIGHT_GAP, SIDEBAR_W, SURFACE_2, SURFACE_3, TAB_ACTIVE, TAB_CLOSE_RADIUS,
    TAB_HOVER, TAB_LOGO, TAB_LOGO_X, TAB_TITLE_X, TEXT, TITLE_BAR_H, USAGE_ACTIVE_BG,
    USAGE_ACTIVE_GLYPH,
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
/// The Agent usage icon is enabled (highlighted while its view is active, filled on hover); the
/// activity and globe icons are drawn disabled and never show a hover: they have no behaviour
/// yet. A caption button shows its hover fill (and a brighter glyph) while it
/// is under the pointer; pressing does not change its look.
pub fn draw_title_bar(c: &mut dyn Canvas, l: &ChromeLayout, s: &ChromeState) {
    c.fill_rect(l.title_bar, BG);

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

    for slot in 0..l.tabs.len() {
        draw_tab(c, l, s, slot);
    }

    if s.hover == Some(ChromeHit::NewTab) {
        c.fill_round_rect(
            centered_square(l.new_tab, PLUS_HOVER),
            ICON_RADIUS,
            SURFACE_2,
        );
    }
    glyph(c, l.new_tab, GLYPH_ADD, TextStyle::Glyph, ICON);

    let usage = l.right_icons[0];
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
    for (r, g) in l.right_icons[1..].iter().zip([GLYPH_PULSE, GLYPH_GLOBE]) {
        glyph(c, *r, g, TextStyle::GlyphLarge, DISABLED);
    }

    draw_caption_buttons(c, l, s);

    // The hairline stops at the caption buttons, so their hover fills are full height.
    hline(c, 0.0, l.caption[0].x, TITLE_BAR_H - 1.0, HAIRLINE);
    if s.sidebar_open {
        vline(c, SIDEBAR_W, 0.0, TITLE_BAR_H, HAIRLINE);
    }
}

/// One tab slot: fill, logo, bell dot, title, close glyph and the separator after it.
fn draw_tab(c: &mut dyn Canvas, l: &ChromeLayout, s: &ChromeState, slot: usize) {
    let tab = l.tab_in_slot(slot, s.active);
    let (Some(view), Some(&rect), Some(&close)) =
        (s.tabs.get(tab), l.tabs.get(slot), l.tab_close.get(slot))
    else {
        return;
    };
    let active = tab == s.active;
    let hovered = matches!(s.hover, Some(ChromeHit::Tab(i) | ChromeHit::TabClose(i)) if i == tab);
    // The fill leaves the bottom hairline visible.
    let fill = RectF {
        h: rect.h - 1.0,
        ..rect
    };
    if active {
        c.fill_rect(fill, TAB_ACTIVE);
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
        TabKind::Terminal => c.logo(view.logo, icon),
        TabKind::NewSession => glyph(c, icon, GLYPH_ADD, TextStyle::Glyph, fg),
        TabKind::Usage => glyph(c, icon, GLYPH_CHART, TextStyle::Glyph, fg),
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
    c.text(title, &view.title, TextStyle::Body, fg, Align::Start);

    if close_shown(s, tab) {
        if s.hover == Some(ChromeHit::TabClose(tab)) {
            c.fill_round_rect(close, TAB_CLOSE_RADIUS, SURFACE_3);
        }
        glyph(c, close, GLYPH_CLOSE, TextStyle::Glyph, fg);
    }
    vline(c, rect.x + rect.w, 0.0, TITLE_BAR_H, HAIRLINE);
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
mod tests {
    use super::super::recorder::{Op, RecordingCanvas};
    use super::super::theme::{
        ACCENT, CAPTION_HOVER, CAPTION_UNFOCUSED, CLOSE_GLYPH_HOVER, CLOSE_HOVER, DISABLED,
        HAIRLINE, ICON, SIDEBAR_W, SURFACE_2, TAB_ACTIVE, TAB_HOVER, TAB_TITLE_X, TEXT,
        USAGE_ACTIVE_BG, USAGE_ACTIVE_GLYPH,
    };
    use super::super::{ChromeHit, TabKind, TabView};
    use super::*;
    use dolf_render::{Color, LogoId, RectF, TextStyle};
    use dolf_window::CaptionButton;

    const CLIENT: (f32, f32) = (1280.0, 800.0);

    fn state(titles: &[&str], active: usize, sidebar_open: bool) -> ChromeState {
        ChromeState {
            tabs: titles
                .iter()
                .map(|t| TabView {
                    title: (*t).to_owned(),
                    logo: LogoId::Terminal,
                    bell: false,
                    kind: TabKind::Terminal,
                })
                .collect(),
            active,
            sidebar_open,
            focused: true,
            ..ChromeState::default()
        }
    }

    fn draw(s: &ChromeState) -> (ChromeLayout, RecordingCanvas) {
        let l = ChromeLayout::compute(CLIENT, s.tabs.len(), s.sidebar_open);
        let mut c = RecordingCanvas::new(1.0);
        draw_title_bar(&mut c, &l, s);
        (l, c)
    }

    fn glyph(g: char) -> String {
        g.to_string()
    }

    /// The colour of the text op drawing `s` inside `r`.
    fn text_color_in(c: &RecordingCanvas, s: &str, r: RectF) -> Option<Color> {
        c.texts_of(s).find_map(|op| match op {
            Op::Text { r: tr, c, .. } if overlaps(*tr, r) => Some(*c),
            _ => None,
        })
    }

    fn overlaps(a: RectF, b: RectF) -> bool {
        a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h
    }

    fn fill_in(c: &RecordingCanvas, r: RectF) -> Vec<Color> {
        c.fills()
            .filter(|(fr, _)| overlaps(*fr, r) && fr.w < 1000.0)
            .map(|(_, col)| col)
            .collect()
    }

    fn no_fill_in(c: &RecordingCanvas, r: RectF) -> bool {
        fill_in(c, r).is_empty()
    }

    fn near(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn empty_title_shows_the_shell_name() {
        assert_eq!(tab_label("", "cmd"), "cmd");
        assert_eq!(tab_label("   ", "cmd"), "cmd");
        assert_eq!(tab_label("~/dev", "cmd"), "~/dev");
    }

    #[test]
    fn tab_title_is_trimmed_to_its_width() {
        let long = "x".repeat(256);
        let titles: Vec<&str> = (0..12).map(|_| long.as_str()).collect();
        let mut s = state(&titles, 0, true);
        s.tabs[1].bell = true;
        let (l, c) = draw(&s);
        let ops: Vec<&Op> = c.texts_of(&long).collect();
        assert_eq!(ops.len(), l.tabs.len());
        for (op, tab) in ops.iter().zip(&l.tabs) {
            let Op::Text {
                r, drawn, style, ..
            } = op
            else {
                unreachable!()
            };
            assert_eq!(*style, TextStyle::Body);
            assert!(r.x >= tab.x + TAB_TITLE_X, "{r:?} in {tab:?}");
            assert!(r.w <= tab.w - 38.0 - 24.0, "{r:?} in {tab:?}");
            assert!(*drawn <= r.w);
        }
    }

    #[test]
    fn maximized_draws_restore_glyph() {
        let mut s = state(&["a"], 0, true);
        s.maximized = true;
        let (_, c) = draw(&s);
        assert!(c.has_text(&glyph('\u{E923}')));
        assert!(!c.has_text(&glyph('\u{E922}')));
        s.maximized = false;
        let (_, c) = draw(&s);
        assert!(c.has_text(&glyph('\u{E922}')));
        assert!(!c.has_text(&glyph('\u{E923}')));
        assert!(c.has_text(&glyph('\u{E921}')) && c.has_text(&glyph('\u{E8BB}')));
    }

    #[test]
    fn disabled_right_icons_have_no_hover() {
        let mut s = state(&["a"], 0, true);
        let (l, _) = draw(&s);
        assert_eq!(
            l.hit(&s, (l.right_icons[0].x + 16.0, 22.0)),
            Some(ChromeHit::Usage)
        );
        for hit in [ChromeHit::Activity, ChromeHit::Globe] {
            s.hover = Some(hit);
            let (l, c) = draw(&s);
            for r in &l.right_icons[1..] {
                assert!(no_fill_in(&c, *r));
            }
            for (r, g) in l.right_icons[1..].iter().zip(['\u{E95E}', '\u{E774}']) {
                assert_eq!(text_color_in(&c, &glyph(g), *r), Some(DISABLED));
            }
        }
    }

    #[test]
    fn usage_icon_is_enabled_and_hovers() {
        let mut s = state(&["a"], 0, true);
        let (l, c) = draw(&s);
        assert!(no_fill_in(&c, l.right_icons[0]));
        assert_eq!(
            text_color_in(&c, &glyph('\u{E9D2}'), l.right_icons[0]),
            Some(ICON)
        );
        s.hover = Some(ChromeHit::Usage);
        let (l, c) = draw(&s);
        assert_eq!(fill_in(&c, l.right_icons[0]), vec![SURFACE_2]);
        assert_eq!(
            text_color_in(&c, &glyph('\u{E9D2}'), l.right_icons[0]),
            Some(TEXT)
        );
    }

    #[test]
    fn active_usage_icon_is_highlighted() {
        let mut s = state(&["a"], 0, true);
        s.usage_active = true;
        let (l, c) = draw(&s);
        assert_eq!(fill_in(&c, l.right_icons[0]), vec![USAGE_ACTIVE_BG]);
        assert_eq!(USAGE_ACTIVE_BG, Color(0x001d_2a3d));
        assert_eq!(
            text_color_in(&c, &glyph('\u{E9D2}'), l.right_icons[0]),
            Some(USAGE_ACTIVE_GLYPH)
        );
        assert_eq!(USAGE_ACTIVE_GLYPH, Color(0x008a_b8ff));
    }

    #[test]
    fn view_tabs_draw_their_glyph() {
        let mut s = state(&["t", "n", "u"], 0, true);
        s.tabs[1].kind = TabKind::NewSession;
        s.tabs[2].kind = TabKind::Usage;
        let (l, c) = draw(&s);
        let logos = c
            .ops
            .iter()
            .filter(|op| matches!(op, Op::Logo { .. }))
            .count();
        assert_eq!(logos, 1);
        assert_eq!(text_color_in(&c, "\u{E710}", l.tabs[1]), Some(ICON));
        assert_eq!(text_color_in(&c, "\u{E9D2}", l.tabs[2]), Some(ICON));
    }

    #[test]
    fn active_and_hovered_tabs_are_filled() {
        let mut s = state(&["a", "b", "c"], 0, true);
        s.hover = Some(ChromeHit::Tab(2));
        let (l, c) = draw(&s);
        assert_eq!(fill_in(&c, l.tabs[0]), vec![TAB_ACTIVE]);
        assert!(no_fill_in(&c, l.tabs[1]));
        assert_eq!(fill_in(&c, l.tabs[2]), vec![TAB_HOVER]);
        assert_eq!(text_color_in(&c, "a", l.tabs[0]), Some(TEXT));
        assert_eq!(text_color_in(&c, "b", l.tabs[1]), Some(ICON));
        // The close glyph shows on the active and the hovered tab only.
        let close = glyph('\u{E8BB}');
        assert!(text_color_in(&c, &close, l.tab_close[0]).is_some());
        assert!(text_color_in(&c, &close, l.tab_close[1]).is_none());
        assert!(text_color_in(&c, &close, l.tab_close[2]).is_some());
        // Every tab has its logo and a separator after it.
        let logos = c
            .ops
            .iter()
            .filter(|op| matches!(op, Op::Logo { id: LogoId::Terminal, r } if near(r.w, 16.0)))
            .count();
        assert_eq!(logos, 3);
        for t in &l.tabs {
            let x = t.x + t.w + 0.5;
            assert!(c.ops.iter().any(|op| matches!(op,
                Op::Line { from, to, c, .. }
                    if near(from.0, x) && near(to.0, x) && *c == HAIRLINE)));
        }
    }

    #[test]
    fn bell_draws_an_accent_dot_before_the_title() {
        let mut s = state(&["a", "b"], 0, true);
        s.tabs[1].bell = true;
        let (l, c) = draw(&s);
        let dots: Vec<RectF> = c
            .fills()
            .filter(|(_, col)| *col == ACCENT)
            .map(|(r, _)| r)
            .collect();
        assert_eq!(dots.len(), 1);
        let dot = dots[0];
        assert!((dot.w - 6.0).abs() < 1e-3 && (dot.h - 6.0).abs() < 1e-3);
        assert!(dot.x >= l.tabs[1].x + TAB_TITLE_X);
        let Some(Op::Text { r, .. }) = c.texts_of("b").next() else {
            panic!("no title")
        };
        assert!(r.x >= dot.x + dot.w);
    }

    #[test]
    fn caption_hover_and_focus_colours() {
        let mut s = state(&["a"], 0, true);
        s.hover = Some(ChromeHit::Caption(CaptionButton::Close));
        let (l, c) = draw(&s);
        assert_eq!(fill_in(&c, l.caption[2]), vec![CLOSE_HOVER]);
        assert_eq!(
            text_color_in(&c, &glyph('\u{E8BB}'), l.caption[2]),
            Some(CLOSE_GLYPH_HOVER)
        );
        s.hover = Some(ChromeHit::Caption(CaptionButton::Minimize));
        let (l, c) = draw(&s);
        assert_eq!(fill_in(&c, l.caption[0]), vec![CAPTION_HOVER]);
        assert_eq!(
            text_color_in(&c, &glyph('\u{E921}'), l.caption[0]),
            Some(TEXT)
        );
        assert!(no_fill_in(&c, l.caption[2]));

        // Focused and idle: the glyphs are icons, like the rest of the bar.
        s.hover = None;
        let (l, c) = draw(&s);
        for (r, g) in l.caption.iter().zip(['\u{E921}', '\u{E922}', '\u{E8BB}']) {
            assert_eq!(text_color_in(&c, &glyph(g), *r), Some(ICON));
        }

        s.hover = None;
        s.focused = false;
        let (l, c) = draw(&s);
        for (r, g) in l.caption.iter().zip(['\u{E921}', '\u{E922}', '\u{E8BB}']) {
            assert_eq!(text_color_in(&c, &glyph(g), *r), Some(CAPTION_UNFOCUSED));
        }
    }

    #[test]
    fn bottom_hairline_stops_at_the_caption_buttons() {
        let s = state(&["a"], 0, true);
        let (l, c) = draw(&s);
        let hairlines: Vec<(f32, f32)> = c
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Line { from, to, .. } if near(from.1, 43.5) && near(to.1, 43.5) => {
                    Some((from.0, to.0))
                }
                _ => None,
            })
            .collect();
        assert_eq!(hairlines.len(), 1);
        let (x0, x1) = hairlines[0];
        assert!(near(x0, 0.0) && near(x1, l.caption[0].x), "{hairlines:?}");
    }

    #[test]
    fn sidebar_label_and_separator_only_with_the_sidebar_open() {
        let s = state(&["a"], 0, true);
        let (_, c) = draw(&s);
        assert!(c.has_text("DolfTerm"));
        let sep = |c: &RecordingCanvas| {
            c.ops.iter().any(|op| {
                matches!(op, Op::Line { from, to, .. }
                    if near(from.0, SIDEBAR_W + 0.5) && near(to.0, SIDEBAR_W + 0.5))
            })
        };
        assert!(sep(&c));
        let s = state(&["a"], 0, false);
        let (_, c) = draw(&s);
        assert!(!c.has_text("DolfTerm"));
        assert!(!sep(&c));
        assert!(c.has_text(&glyph('\u{E700}')) && c.has_text(&glyph('\u{E710}')));
    }

    #[test]
    fn overflowing_active_tab_is_drawn_in_the_last_slot() {
        let titles: Vec<String> = (0..40).map(|i| format!("t{i}")).collect();
        let refs: Vec<&str> = titles.iter().map(String::as_str).collect();
        let s = state(&refs, 39, true);
        let (l, c) = draw(&s);
        let last = l.tabs[l.tabs.len() - 1];
        assert_eq!(text_color_in(&c, "t39", last), Some(TEXT));
        assert_eq!(fill_in(&c, last), vec![TAB_ACTIVE]);
        assert!(!c.has_text(&format!("t{}", l.tabs.len() - 1)));
    }
}
