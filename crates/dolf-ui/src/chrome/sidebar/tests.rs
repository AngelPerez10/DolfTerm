mod status;

use std::time::Duration;

use dolf_render::{LogoId, RectF, TextStyle};

use super::super::recorder::{Op, RecordingCanvas};
use super::super::theme::{HAIRLINE, MUTED_LABEL, SESSION_ACTIVE, SURFACE_1, TAB_HOVER};
use super::super::{ChromeHit, ChromeLayout, ChromeState, StatusFilter, TabKind, TabView};
use super::rows::{ListItem, list_items};
use super::*;
use crate::chrome::theme::SESSION_META;
use crate::text_field::TextField;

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
            ..SidebarView::default()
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
    let search = TextField::single_line(100);
    let _ = draw_sidebar(
        &mut c,
        &l,
        s,
        &FieldView {
            field: &search,
            last: None,
            focused: false,
        },
    );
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
    assert!(
        c.fills()
            .any(|(r, col)| r == active && col == SESSION_ACTIVE)
    );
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
    // Group headers carry the folder names, in the metadata colour.
    for name in ["dev", "other"] {
        assert!(
            c.texts_of(name).any(|op| matches!(op,
                Op::Text { style: TextStyle::Label, c, .. } if *c == SESSION_META)),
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
    assert!(
        c.fills()
            .any(|(r, col)| r == focused && col == SESSION_ACTIVE)
    );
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
    assert_eq!(l.hit(&s, center(parts.search)), Some(ChromeHit::Search));
    // The middle segment is Waiting: disabled, but its tooltip says why.
    assert_eq!(
        l.hit(&s, center(parts.segments)),
        Some(ChromeHit::Status(StatusFilter::Waiting))
    );
    // The footer is not hit.
    assert_eq!(l.hit(&s, (20.0, 790.0)), None);
    // A closed sidebar hits nothing there.
    let l = ChromeLayout::compute(CLIENT, 3, false);
    assert_eq!(l.hit(&s, (100.0, 200.0)), None);
}

#[test]
fn disabled_controls_do_not_hover() {
    let mut s = state(&["dev"], 0);
    let (l, plain) = draw(&s);
    for hit in [ChromeHit::Folder, ChromeHit::Status(StatusFilter::Waiting)] {
        s.hover = Some(hit);
        let (_, hot) = draw(&s);
        assert_eq!(plain.ops, hot.ops);
    }
    let parts = l.sidebar_parts.expect("parts");
    // The enabled button does react to the pointer.
    s.hover = Some(ChromeHit::NewSession);
    let (_, hot) = draw(&s);
    assert_ne!(plain.ops, hot.ops);
    // Disabled text and icons use the disabled colour.
    for t in ["Waiting", "Archived"] {
        assert!(
            plain
                .texts_of(t)
                .all(|op| matches!(op, Op::Text { c, .. } if *c == MUTED_LABEL)),
            "{t}"
        );
        assert!(plain.has_text(t), "{t}");
    }
    assert!(
        plain
            .fills()
            .any(|(r, c)| r == parts.folder && c == SURFACE_1)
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
        assert!(c.fills().any(|(r, col)| r == rect && col == SESSION_ACTIVE));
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
