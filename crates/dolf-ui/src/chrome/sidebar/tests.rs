use std::time::Duration;

use super::super::recorder::{Op, RecordingCanvas};
use super::super::theme::{DISABLED, HAIRLINE, SURFACE_2, TAB_ACTIVE, TAB_HOVER};
use super::super::{ChromeHit, ChromeLayout, ChromeState, TabKind, TabView};
use super::*;
use dolf_render::{LogoId, RectF, TextStyle};

const CLIENT: (f32, f32) = (1280.0, 800.0);

fn row(tab: usize, group: &str) -> SessionRow {
    SessionRow {
        tab,
        pane: crate::PaneId(tab as u64 + 1),
        focused: true,
        title: format!("session {tab}"),
        logo: LogoId::Terminal,
        group: group.to_owned(),
        age: Duration::from_secs(5),
        status: RowStatus::None,
    }
}

/// One tab per row, `groups[i]` being the folder of tab `i`.
fn state(groups: &[&str], active: usize) -> ChromeState {
    ChromeState {
        tabs: groups
            .iter()
            .enumerate()
            .map(|(i, _)| TabView {
                title: format!("session {i}"),
                logo: LogoId::Terminal,
                bell: false,
                kind: TabKind::Terminal,
            })
            .collect(),
        active,
        sidebar_open: true,
        focused: true,
        sidebar: SidebarView {
            rows: groups.iter().enumerate().map(|(i, g)| row(i, g)).collect(),
            agents: vec![LogoId::Claude, LogoId::OpenAi],
        },
        ..ChromeState::default()
    }
}

fn draw(s: &ChromeState) -> (ChromeLayout, RecordingCanvas) {
    draw_in(CLIENT, s)
}

fn draw_in(client: (f32, f32), s: &ChromeState) -> (ChromeLayout, RecordingCanvas) {
    let l = ChromeLayout::compute(client, s.tabs.len(), s.sidebar_open);
    let mut c = RecordingCanvas::new(1.0);
    draw_sidebar(&mut c, &l, s);
    (l, c)
}

fn center(r: RectF) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// The rectangle of the row of `tab` among the visible items.
fn row_rect(l: &ChromeLayout, s: &ChromeState, tab: usize) -> Option<RectF> {
    let parts = l.sidebar_parts?;
    list_items(parts.list, s)
        .into_iter()
        .find_map(|it| match it {
            ListItem::Row { row, rect } if s.sidebar.rows[row].tab == tab => Some(rect),
            _ => None,
        })
}

/// The rectangle of the row at `index` in the rows of `s`, if it is visible.
fn row_rect_at(l: &ChromeLayout, s: &ChromeState, index: usize) -> Option<RectF> {
    let parts = l.sidebar_parts?;
    list_items(parts.list, s)
        .into_iter()
        .find_map(|it| match it {
            ListItem::Row { row, rect } if row == index => Some(rect),
            _ => None,
        })
}

#[test]
fn rows_group_by_folder_in_tab_order() {
    let rows = vec![row(0, "dev"), row(1, "DolfTerm"), row(2, "dev")];
    assert_eq!(
        group_rows(&rows),
        vec![
            ("dev".to_owned(), vec![0, 2]),
            ("DolfTerm".to_owned(), vec![1])
        ]
    );
    assert_eq!(group_rows(&[]).len(), 0);
}

#[test]
fn relative_age_buckets() {
    let age = |s: u64| relative_age(Duration::from_secs(s));
    assert_eq!(age(0), "now");
    assert_eq!(age(59), "now");
    assert_eq!(age(61), "1m");
    assert_eq!(age(3599), "59m");
    assert_eq!(age(3600), "1h");
    assert_eq!(age(86_399), "23h");
    assert_eq!(age(86_400), "1d");
    assert_eq!(age(90_000), "1d");
}

#[test]
fn empty_sidebar_shows_no_agents_running() {
    let s = state(&[], 0);
    let (_, c) = draw(&s);
    assert!(c.has_text("No agents running"));
    // With rows, the empty state goes away.
    let (_, c) = draw(&state(&["dev"], 0));
    assert!(!c.has_text("No agents running"));
}

#[test]
fn active_row_is_highlighted() {
    let mut s = state(&["dev", "dev", "other"], 1);
    s.hover = Some(ChromeHit::SessionRow {
        tab: 2,
        pane: crate::PaneId(3),
    });
    let (l, c) = draw(&s);
    let active = row_rect(&l, &s, 1).expect("active row");
    let hovered = row_rect(&l, &s, 2).expect("hovered row");
    let idle = row_rect(&l, &s, 0).expect("idle row");
    assert!(near(active.h, 44.0));
    assert!(c.fills().any(|(r, col)| r == active && col == TAB_ACTIVE));
    assert!(c.fills().any(|(r, col)| r == hovered && col == TAB_HOVER));
    assert!(!c.fills().any(|(r, _)| r == idle));
    // Every row shows its logo (16), title and age.
    assert!(c.has_text("session 0") && c.has_text("now"));
    let logos = c
        .ops
        .iter()
        .filter(|op| matches!(op, Op::Logo { id: LogoId::Terminal, r } if near(r.w, 16.0)))
        .count();
    assert_eq!(logos, 3);
    // Group headers carry the folder names, in the secondary colour.
    for name in ["dev", "other"] {
        assert!(
            c.texts_of(name).any(|op| matches!(op,
                Op::Text { style: TextStyle::Label, c, .. } if *c == TEXT_SECONDARY)),
            "{name}"
        );
    }
}

#[test]
fn only_the_focused_pane_of_the_active_tab_is_highlighted() {
    // Tab 0 has two panes (rows 0 and 1); its second pane has the focus.
    let mut s = state(&["dev", "dev"], 0);
    s.sidebar.rows[1].tab = 0;
    s.sidebar.rows[0].focused = false;
    s.tabs.truncate(1);
    s.hover = Some(ChromeHit::SessionRow {
        tab: 0,
        pane: crate::PaneId(1),
    });
    let (l, c) = draw(&s);
    let unfocused = row_rect_at(&l, &s, 0).expect("row of the first pane");
    let focused = row_rect_at(&l, &s, 1).expect("row of the second pane");
    assert!(c.fills().any(|(r, col)| r == focused && col == TAB_ACTIVE));
    assert!(c.fills().any(|(r, col)| r == unfocused && col == TAB_HOVER));
    // Each row's hit names its pane.
    assert_eq!(
        l.hit(&s, center(unfocused)),
        Some(ChromeHit::SessionRow {
            tab: 0,
            pane: crate::PaneId(1)
        })
    );
    assert_eq!(
        l.hit(&s, center(focused)),
        Some(ChromeHit::SessionRow {
            tab: 0,
            pane: crate::PaneId(2)
        })
    );
}

#[test]
fn session_row_hit_returns_its_tab() {
    let s = state(&["dev", "DolfTerm", "dev"], 0);
    let l = ChromeLayout::compute(CLIENT, 3, true);
    // Rows in order: dev header, tab 0, tab 2, DolfTerm header, tab 1.
    let r2 = row_rect(&l, &s, 2).expect("row of tab 2");
    let r1 = row_rect(&l, &s, 1).expect("row of tab 1");
    let r0 = row_rect(&l, &s, 0).expect("row of tab 0");
    assert!(r0.y < r2.y && r2.y < r1.y);
    assert_eq!(
        l.hit(&s, center(r2)),
        Some(ChromeHit::SessionRow {
            tab: 2,
            pane: crate::PaneId(3)
        })
    );
    assert_eq!(
        l.hit(&s, center(r1)),
        Some(ChromeHit::SessionRow {
            tab: 1,
            pane: crate::PaneId(2)
        })
    );
    assert_eq!(
        l.hit(&s, center(r0)),
        Some(ChromeHit::SessionRow {
            tab: 0,
            pane: crate::PaneId(1)
        })
    );
    // A header hits nothing.
    assert_eq!(l.hit(&s, (20.0, r0.y - 10.0)), None);
    let parts = l.sidebar_parts.expect("parts");
    assert_eq!(
        l.hit(&s, center(parts.new_session)),
        Some(ChromeHit::NewSession)
    );
    assert_eq!(l.hit(&s, center(parts.folder)), Some(ChromeHit::Folder));
    // The disabled controls and the footer are not hit.
    assert_eq!(l.hit(&s, center(parts.search)), None);
    assert_eq!(l.hit(&s, center(parts.segments)), None);
    assert_eq!(l.hit(&s, (20.0, 790.0)), None);
    // A closed sidebar hits nothing there.
    let l = ChromeLayout::compute(CLIENT, 3, false);
    assert_eq!(l.hit(&s, (100.0, 200.0)), None);
}

#[test]
fn disabled_controls_do_not_hover() {
    let mut s = state(&["dev"], 0);
    let (l, plain) = draw(&s);
    s.hover = Some(ChromeHit::Folder);
    let (_, hot) = draw(&s);
    assert_eq!(plain.ops, hot.ops);
    let parts = l.sidebar_parts.expect("parts");
    // The enabled button does react to the pointer.
    s.hover = Some(ChromeHit::NewSession);
    let (_, hot) = draw(&s);
    assert_ne!(plain.ops, hot.ops);
    // Disabled text and icons use the disabled colour.
    for t in ["Search agents", "/", "Waiting", "Working", "Archived"] {
        assert!(
            plain
                .texts_of(t)
                .all(|op| matches!(op, Op::Text { c, .. } if *c == DISABLED)),
            "{t}"
        );
        assert!(plain.has_text(t), "{t}");
    }
    assert!(
        plain
            .fills()
            .any(|(r, c)| r == parts.folder && c == SURFACE_2)
    );
}

#[test]
fn sidebar_never_invents_counts() {
    let mut with_rows = state(&["dev", "ops"], 1);
    for r in &mut with_rows.sidebar.rows {
        r.title = "agent".to_owned();
    }
    for s in [state(&[], 0), with_rows] {
        let (_, c) = draw(&s);
        for op in &c.ops {
            if let Op::Text { s, .. } = op {
                assert!(!s.chars().any(|ch| ch.is_ascii_digit()), "{s}");
            }
        }
    }
}

#[test]
fn sidebar_matches_the_prototype_measures() {
    let s = state(&[], 0);
    let (l, c) = draw(&s);
    let p = l.sidebar_parts.expect("parts");
    assert_eq!(
        p.new_session,
        RectF {
            x: 10.0,
            y: 56.0,
            w: 214.0,
            h: 38.0
        }
    );
    assert_eq!(
        p.folder,
        RectF {
            x: 232.0,
            y: 56.0,
            w: 38.0,
            h: 38.0
        }
    );
    assert!(near(p.search.h, 36.0) && near(p.segments.h, 36.0));
    assert!(near(p.footer_y, 800.0 - 84.0));
    assert!(c.has_text("Ctrl+Shift+T") && c.has_text("New session") && c.has_text("All"));
    // The footer hairline and the two agent logos at 16 DIP with stride 33.
    assert!(c.ops.iter().any(|op| matches!(op,
        Op::Line { from, c, .. } if near(from.1, p.footer_y + 0.5) && *c == HAIRLINE)));
    let logos: Vec<RectF> = c
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Logo { r, .. } => Some(*r),
            _ => None,
        })
        .collect();
    assert_eq!(logos.len(), 2);
    assert!(near(logos[1].x - logos[0].x, 33.0) && near(logos[0].w, 16.0));
}

#[test]
fn overflowing_rows_keep_the_active_one_visible() {
    let groups: Vec<String> = (0..32).map(|i| format!("f{}", i / 4)).collect();
    let refs: Vec<&str> = groups.iter().map(String::as_str).collect();
    for active in [0, 1, 17, 31] {
        let s = state(&refs, active);
        let (l, c) = draw_in((1280.0, 700.0), &s);
        let list = l.sidebar_parts.expect("parts").list;
        let rect = row_rect(&l, &s, active).expect("active row visible");
        assert!(rect.y >= list.y && rect.y + rect.h <= list.y + list.h);
        assert!(c.fills().any(|(r, col)| r == rect && col == TAB_ACTIVE));
        // Nothing is drawn over the footer.
        let items = list_items(list, &s);
        assert!(items.len() < 40);
        for it in items {
            let (ListItem::Header { rect, .. } | ListItem::Row { rect, .. }) = it;
            assert!(rect.y + rect.h <= list.y + list.h + 1e-3);
        }
    }
}

#[test]
fn rows_of_missing_tabs_are_not_shown_or_hit() {
    let mut s = state(&["dev", "dev"], 0);
    s.tabs.truncate(1);
    let l = ChromeLayout::compute(CLIENT, 1, true);
    assert!(row_rect(&l, &s, 1).is_none());
    let parts = l.sidebar_parts.expect("parts");
    let second = RectF {
        y: parts.list.y + 28.0 + 44.0,
        h: 44.0,
        ..parts.list
    };
    assert_eq!(l.hit(&s, center(second)), None);
}

#[test]
fn long_titles_and_folders_are_trimmed() {
    let long = "x".repeat(256);
    let mut s = state(&["dev"], 0);
    s.sidebar.rows[0].title.clone_from(&long);
    s.sidebar.rows[0].group.clone_from(&long);
    let (l, c) = draw(&s);
    let list = l.sidebar_parts.expect("parts").list;
    for op in c.texts_of(&long) {
        let Op::Text { r, drawn, .. } = op else {
            unreachable!()
        };
        assert!(r.x >= list.x && r.x + r.w <= list.x + list.w, "{r:?}");
        assert!(*drawn <= r.w);
    }
    assert_eq!(c.texts_of(&long).count(), 2);
}

#[test]
fn closed_sidebar_draws_nothing() {
    let mut s = state(&["dev"], 0);
    s.sidebar_open = false;
    let (_, c) = draw(&s);
    assert_eq!(c.ops.len(), 0);
}

/// Green of the `Done` dot and subtitle (#4ADE80).
const GREEN: Color = Color(0x004a_de80);

/// One `dev` row for tab 0 (active) with `logo`, `status` and `title`.
fn status_state(logo: LogoId, status: RowStatus, title: &str) -> ChromeState {
    let mut s = state(&["dev"], 0);
    s.sidebar.rows[0].logo = logo;
    s.sidebar.rows[0].status = status;
    s.sidebar.rows[0].title = title.to_owned();
    s
}

/// The logo rectangle of the row `r`.
fn logo_rect(r: RectF) -> RectF {
    RectF {
        x: r.x + ROW_LOGO_X,
        y: r.y + (r.h - LOGO) / 2.0,
        w: LOGO,
        h: LOGO,
    }
}

/// The 8 DIP status square of the row `r`: its top-right corner is the logo's, moved 3 DIP
/// right and 3 DIP up.
fn overlay_rect(r: RectF) -> RectF {
    let logo = logo_rect(r);
    RectF {
        x: logo.x + logo.w - 8.0 + 3.0,
        y: logo.y - 3.0,
        w: 8.0,
        h: 8.0,
    }
}

fn inside(inner: RectF, outer: RectF) -> bool {
    inner.x >= outer.x - 1e-3
        && inner.y >= outer.y - 1e-3
        && inner.x + inner.w <= outer.x + outer.w + 1e-3
        && inner.y + inner.h <= outer.y + outer.h + 1e-3
}

/// The `text` calls inside the row `row` that drew `s` (the segmented control also says
/// `Working`).
fn row_texts<'a>(c: &'a RecordingCanvas, row: RectF, s: &'a str) -> Vec<&'a Op> {
    c.texts_of(s)
        .filter(|op| matches!(op, Op::Text { r, .. } if inside(*r, row)))
        .collect()
}

/// The rectangle, colour and style of the only `text` call inside `row` that drew `s`.
fn text_of(c: &RecordingCanvas, row: RectF, s: &str) -> (RectF, Color, TextStyle) {
    let all = row_texts(c, row, s);
    assert_eq!(all.len(), 1, "{s}");
    let Op::Text { r, c, style, .. } = all[0] else {
        unreachable!()
    };
    (*r, *c, *style)
}

#[test]
fn agent_row_draws_its_logo() {
    let s = status_state(LogoId::Claude, RowStatus::None, "Claude Code");
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    assert!(
        c.ops
            .iter()
            .any(|op| matches!(op, Op::Logo { id: LogoId::Claude, r } if *r == logo_rect(rect)))
    );
}

#[test]
fn working_row_has_subtitle_and_spinner() {
    let s = status_state(
        LogoId::Claude,
        RowStatus::Working { phase: 2 },
        "Claude Code",
    );
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    let (sub, col, style) = text_of(&c, rect, "Working");
    assert_eq!((col, style), (TEXT_SECONDARY, TextStyle::Small));
    assert!(near(sub.x, rect.x + ROW_TITLE_X) && near(sub.y, rect.y + 22.0) && near(sub.h, 16.0));
    let (title, _, _) = text_of(&c, rect, "Claude Code");
    assert!(near(title.x, sub.x) && near(title.y, rect.y + 6.0) && near(title.h, 18.0));
    let zone = overlay_rect(rect);
    let dots: Vec<(RectF, Color)> = c.fills().filter(|(r, _)| inside(*r, zone)).collect();
    assert_eq!(dots.len(), 8, "{dots:?}");
    for (k, (r, col)) in dots.iter().enumerate() {
        assert!(near(r.w, 2.0) && near(r.h, 2.0), "{r:?}");
        let want = match k {
            2 => TEXT,
            1 => TEXT_SECONDARY,
            _ => DISABLED,
        };
        assert_eq!(*col, want, "dot {k}");
    }
    assert_eq!(row_texts(&c, rect, "Done").len(), 0);
    // Under the dots, a 10 DIP disc in the row's fill (the row is active), centred on the
    // status square, drawn before them.
    let centre = center(zone);
    let disc = c.ops.iter().position(|op| {
        matches!(*op,
        Op::FillRoundRect { r, c, .. } if c == TAB_ACTIVE && near(r.w, 10.0) && near(r.h, 10.0)
            && near(center(r).0, centre.0) && near(center(r).1, centre.1))
    });
    let first_dot = c.ops.iter().position(|op| {
        matches!(*op,
        Op::FillRoundRect { r, .. } if near(r.w, 2.0))
    });
    assert!(disc.expect("disc") < first_dot.expect("dot"));
}

#[test]
fn working_phase_wraps_around() {
    let s = status_state(
        LogoId::Claude,
        RowStatus::Working { phase: 0 },
        "Claude Code",
    );
    let (l, c) = draw(&s);
    let zone = overlay_rect(row_rect(&l, &s, 0).expect("row"));
    let cols: Vec<Color> = c
        .fills()
        .filter(|(r, _)| inside(*r, zone))
        .map(|(_, col)| col)
        .collect();
    assert_eq!(cols.len(), 8);
    assert_eq!((cols[0], cols[7]), (TEXT, TEXT_SECONDARY));
}

#[test]
fn done_row_is_green() {
    let s = status_state(LogoId::Claude, RowStatus::Done, "Claude Code");
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    let (sub, col, style) = text_of(&c, rect, "Done");
    assert_eq!((col, style), (GREEN, TextStyle::Small));
    assert!(near(sub.y, rect.y + 22.0) && near(sub.h, 16.0));
    let (dot_at, dot, radius) = c
        .ops
        .iter()
        .enumerate()
        .find_map(|(i, op)| match *op {
            Op::FillRoundRect { r, radius, c } if c == GREEN => Some((i, r, radius)),
            _ => None,
        })
        .expect("green dot");
    assert!(near(dot.w, 7.0) && near(dot.h, 7.0) && near(radius, 3.5));
    assert!(inside(dot, overlay_rect(rect)));
    // Under it, a 1 DIP ring in the row's fill (the row is active), drawn before the dot.
    let ring_at = c.ops.iter().position(|op| {
        matches!(*op,
        Op::FillRoundRect { r, c, .. } if c == TAB_ACTIVE && near(r.w, 9.0)
            && near(r.x, dot.x - 1.0) && near(r.y, dot.y - 1.0))
    });
    assert!(
        ring_at.is_some_and(|i| i < dot_at),
        "ring at {ring_at:?}, dot at {dot_at}"
    );
    assert_eq!(row_texts(&c, rect, "Working").len(), 0);
}

#[test]
fn plain_row_is_unchanged() {
    let s = status_state(LogoId::Terminal, RowStatus::None, "session 0");
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    assert!(row_texts(&c, rect, "Working").is_empty() && row_texts(&c, rect, "Done").is_empty());
    let (title, _, style) = text_of(&c, rect, "session 0");
    assert_eq!(style, TextStyle::Body);
    assert!(near(title.y, rect.y) && near(title.h, rect.h));
    // No status marks.
    assert!(!c.fills().any(|(r, _)| inside(r, overlay_rect(rect))));
}

#[test]
fn subtitle_never_overlaps_the_age() {
    let long = "y".repeat(200);
    let s = status_state(LogoId::Claude, RowStatus::Done, &long);
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    let (age, _, _) = text_of(&c, rect, "now");
    for t in [long.as_str(), "Done"] {
        let Some(Op::Text { r, drawn, .. }) = row_texts(&c, rect, t).first().copied() else {
            panic!("{t}")
        };
        assert!(r.x + r.w <= age.x - ROW_TITLE_GAP + 1e-3, "{t}: {r:?}");
        assert!(*drawn <= r.w);
    }
}

#[test]
fn agent_titles_drop_leading_status_symbols() {
    assert_eq!(display_title("\u{2733} Claude Code", true), "Claude Code");
    assert_eq!(display_title("\u{2810}\u{2802}  Codex", true), "Codex");
    assert_eq!(display_title("\u{00B7} \u{25CF} build", true), "build");
    assert_eq!(display_title("\u{25D1}x", true), "x");
    // Only for agent rows.
    assert_eq!(
        display_title("\u{2733} Claude Code", false),
        "\u{2733} Claude Code"
    );
    // Letters, digits and symbols elsewhere stay.
    assert_eq!(display_title("Claude \u{2733}", true), "Claude \u{2733}");
    assert_eq!(display_title("42 tasks", true), "42 tasks");
    assert_eq!(display_title("\u{2776} first", true), "\u{2776} first");
    assert_eq!(display_title(" pwsh", true), " pwsh");
    // Never empty.
    assert_eq!(display_title("\u{2733} ", true), "\u{2733} ");
    assert_eq!(display_title("", true), "");
}

#[test]
fn agent_row_title_drops_the_symbol_but_terminal_row_keeps_it() {
    let s = status_state(
        LogoId::Claude,
        RowStatus::Working { phase: 0 },
        "\u{2733} Claude Code",
    );
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    assert_eq!(row_texts(&c, rect, "Claude Code").len(), 1);
    let s = status_state(LogoId::Terminal, RowStatus::None, "\u{2733} Claude Code");
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    assert_eq!(row_texts(&c, rect, "\u{2733} Claude Code").len(), 1);
}
