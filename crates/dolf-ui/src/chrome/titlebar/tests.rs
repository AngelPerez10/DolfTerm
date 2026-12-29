use dolf_render::{Color, LogoId, RectF, TextStyle};
use dolf_window::CaptionButton;

use super::super::recorder::{Op, RecordingCanvas};
use super::super::theme::{
    ACCENT, CAPTION_HOVER, CAPTION_UNFOCUSED, CLOSE_GLYPH_HOVER, CLOSE_HOVER, HAIRLINE, ICON,
    SIDEBAR_W, SURFACE_2, TAB_ACTIVE, TAB_HOVER, TAB_TITLE_X, TEXT, USAGE_ACTIVE_BG,
    USAGE_ACTIVE_GLYPH,
};
use super::super::{ChromeHit, TabKind, TabView};
use super::*;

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

/// Nothing without a function is shown.
#[test]
fn agent_usage_is_the_only_icon_before_the_caption() {
    let s = state(&["a"], 0, true);
    let (l, c) = draw(&s);
    assert_eq!(l.hit(&s, (l.usage.x + 16.0, 22.0)), Some(ChromeHit::Usage));
    for gone in ['\u{E95E}', '\u{E774}'] {
        assert!(!c.has_text(&glyph(gone)));
    }
}

#[test]
fn usage_icon_is_enabled_and_hovers() {
    let mut s = state(&["a"], 0, true);
    let (l, c) = draw(&s);
    assert!(no_fill_in(&c, l.usage));
    assert_eq!(text_color_in(&c, &glyph('\u{E9D2}'), l.usage), Some(ICON));
    s.hover = Some(ChromeHit::Usage);
    let (l, c) = draw(&s);
    assert_eq!(fill_in(&c, l.usage), vec![SURFACE_2]);
    assert_eq!(text_color_in(&c, &glyph('\u{E9D2}'), l.usage), Some(TEXT));
}

#[test]
fn active_usage_icon_is_highlighted() {
    let mut s = state(&["a"], 0, true);
    s.usage_active = true;
    let (l, c) = draw(&s);
    assert_eq!(fill_in(&c, l.usage), vec![USAGE_ACTIVE_BG]);
    assert_eq!(USAGE_ACTIVE_BG, Color(0x0024_2425));
    assert_eq!(
        text_color_in(&c, &glyph('\u{E9D2}'), l.usage),
        Some(USAGE_ACTIVE_GLYPH)
    );
    assert_eq!(USAGE_ACTIVE_GLYPH, Color(0x00ed_eded));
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
    let selected = l.tabs[0];
    let marks: Vec<_> = c
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Line { from, to, c, .. } if *c == TEXT => Some((*from, *to)),
            _ => None,
        })
        .collect();
    let mark_y = selected.y + selected.h - 2.0;
    assert_eq!(
        marks,
        vec![(
            (selected.x + 1.0, mark_y),
            (selected.x + selected.w - 1.0, mark_y)
        )]
    );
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

#[test]
fn a_tab_only_marks_its_focused_agent() {
    use crate::chrome::theme::DONE_GREEN;
    use crate::chrome::{RowStatus, SessionRow};
    let mut s = state(&["order", "test"], 0, true);
    for tab in &mut s.tabs {
        tab.logo = LogoId::OpenAi;
    }
    let make_row = |pane, focused, status| SessionRow {
        tab: 0,
        pane: crate::PaneId(pane),
        focused,
        title: "order".into(),
        group: "demo".into(),
        logo: LogoId::OpenAi,
        status,
        age: std::time::Duration::ZERO,
    };
    s.sidebar.rows = vec![
        make_row(1, false, RowStatus::Done),
        make_row(2, true, RowStatus::Working { phase: 3 }),
    ];
    let (layout, canvas) = draw(&s);
    let icon = layout.tabs[0];
    let x = icon.x + TAB_LOGO_X + TAB_LOGO - 1.0;
    let y = (TITLE_BAR_H - TAB_LOGO) / 2.0 + 1.0;
    let is_dot = |r: RectF| near(r.w, 2.0) && near(r.h, 2.0);
    let dots: Vec<_> = canvas.fills().filter(|(r, _)| is_dot(*r)).collect();
    assert_eq!(dots.len(), 8);
    assert!(
        dots.iter()
            .all(|(r, _)| (r.x + 1.0 - x).abs() <= 3.01 && (r.y + 1.0 - y).abs() <= 3.01)
    );
    assert_eq!(dots[3].1, TEXT);
    assert!(!canvas.fills().any(|(_, col)| col == DONE_GREEN));
    s.sidebar.rows[1].status = RowStatus::Done;
    let (_, done) = draw(&s);
    assert_eq!(
        done.fills()
            .filter(|(r, col)| *col == DONE_GREEN && near(r.w, 7.0))
            .count(),
        1
    );
    s.sidebar.rows.clear();
    let (_, filtered) = draw(&s);
    assert!(
        !filtered
            .fills()
            .any(|(r, col)| is_dot(r) || col == DONE_GREEN)
    );
}

/// It follows the pointer over the others, which stay in their places.
#[test]
fn the_dragged_tab_is_drawn_last_and_where_it_is() {
    let titles = ["one", "two", "three"];
    let mut s = state(&titles, 1, true);
    let title_x = |c: &RecordingCanvas, title: &str| {
        let found = c.texts_of(title).find_map(|op| match op {
            Op::Text { r, .. } => Some(r.x),
            _ => None,
        });
        found.unwrap()
    };
    let (l, still) = draw(&s);
    s.dragged_x = Some(l.tabs[1].x + 60.0);
    let (_, moved) = draw(&s);
    assert!(near(title_x(&moved, "two"), title_x(&still, "two") + 60.0));
    for other in ["one", "three"] {
        assert!(near(title_x(&moved, other), title_x(&still, other)));
    }
    let at = |title: &str| {
        let is = |op: &Op| matches!(op, Op::Text { s, .. } if s == title);
        moved.ops.iter().position(is).unwrap()
    };
    assert!(at("two") > at("three") && at("three") > at("one"));
}
