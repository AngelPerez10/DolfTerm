//! Tests of the sidebar's filter: the rows it leaves, its counts, and its two controls.

use std::time::Duration;

use super::super::recorder::{Op, RecordingCanvas};
use super::super::{ChromeLayout, ChromeState, SidebarView, TabKind, TabView, draw_sidebar};
use super::*;
use crate::PaneId;
use crate::text_field::TextField;

const WORKING: RowStatus = RowStatus::Working { phase: 0 };

fn row(tab: usize, title: &str, logo: LogoId, group: &str, status: RowStatus) -> SessionRow {
    SessionRow {
        tab,
        pane: PaneId(tab as u64 + 1),
        focused: true,
        title: title.to_owned(),
        logo,
        group: group.to_owned(),
        age: Duration::from_secs(5),
        status,
    }
}

fn rows() -> Vec<SessionRow> {
    vec![
        row(0, "✳ Fix the parser", LogoId::Claude, "DolfTerm", WORKING),
        row(
            1,
            "cargo test",
            LogoId::Terminal,
            "DolfTerm",
            RowStatus::None,
        ),
        row(2, "Review", LogoId::OpenAi, "Web", RowStatus::Done),
        row(3, "Ñandú", LogoId::Claude, "Web", WORKING),
    ]
}

/// The tabs `filter` leaves of [`rows`], and its view.
fn left(text: &str, status: StatusFilter) -> (Vec<usize>, FilterView) {
    let mut rows = rows();
    let view = RowFilter::new(text, status).apply(&mut rows);
    (rows.iter().map(|r| r.tab).collect(), view)
}

#[test]
fn the_text_is_looked_for_in_the_title_the_agent_and_the_folder() {
    let tabs = |text| left(text, StatusFilter::All).0;
    assert_eq!(tabs(""), [0, 1, 2, 3]);
    assert_eq!(tabs("PARSER"), [0]);
    assert_eq!(tabs("claude"), [0, 3], "the agent's name");
    assert_eq!(tabs("codex"), [2]);
    assert_eq!(tabs("dolfterm"), [0, 1], "the folder");
    assert_eq!(tabs("ñandú"), [3]);
    assert_eq!(tabs("  cargo  "), [1], "the spaces around do not count");
    assert_eq!(tabs("cargo test"), [1]);
    // The symbol the row does not show does not match either.
    assert_eq!(tabs("✳"), [] as [usize; 0]);
    assert_eq!(tabs("nothing"), [] as [usize; 0]);
}

fn counts(all: usize, waiting: usize, working: usize) -> StatusCounts {
    StatusCounts {
        all,
        waiting,
        working,
    }
}

/// An agent that stopped waits for the user, also after they saw that it did.
#[test]
fn waiting_leaves_the_agents_that_stopped() {
    let mut all = rows();
    all.push(row(4, "Seen", LogoId::Claude, "Web", RowStatus::Waiting));
    let view = RowFilter::new("", StatusFilter::Waiting).apply(&mut all);
    let tabs: Vec<_> = all.iter().map(|r| r.tab).collect();
    assert_eq!(tabs, [2, 4], "neither working nor without a task");
    assert_eq!((view.counts, view.hidden), (counts(5, 2, 2), 3));
    let shows = RowFilter::new("", StatusFilter::Waiting);
    assert!(!shows.shows_working("Fix", LogoId::Claude, "DolfTerm"));
}

#[test]
fn working_leaves_the_working_sessions_and_the_counts_follow_the_text() {
    let (tabs, view) = left("", StatusFilter::Working);
    assert_eq!(tabs, [0, 3]);
    assert_eq!(view.counts, counts(4, 1, 2));
    assert_eq!((view.selected, view.hidden), (StatusFilter::Working, 2));
    let (tabs, view) = left("web", StatusFilter::Working);
    assert_eq!(tabs, [3]);
    assert_eq!(view.counts, counts(2, 1, 1));
    assert_eq!(view.hidden, 3);
    let (tabs, view) = left("web", StatusFilter::All);
    assert_eq!(tabs, [2, 3]);
    assert_eq!(view.hidden, 2);
}

#[test]
fn only_a_shown_working_session_moves_its_spinner() {
    let shows = |text, status| {
        RowFilter::new(text, status).shows_working("Fix", LogoId::Claude, "DolfTerm")
    };
    assert!(shows("", StatusFilter::All) && shows("claude", StatusFilter::Working));
    assert!(!shows("codex", StatusFilter::All));
}

#[test]
fn debug_never_shows_the_text() {
    let filter = RowFilter::new("secret", StatusFilter::All);
    let text = format!("{filter:?}");
    assert!(!text.contains("secret") && text.contains('6'), "{text}");
}

/// The sidebar with [`rows`] filtered by `text` and `status`.
fn drawn(text: &str, status: StatusFilter, focused: bool) -> (ChromeState, RecordingCanvas) {
    let mut field = TextField::single_line(100);
    field.insert(text);
    let tab = TabView {
        title: String::new(),
        logo: LogoId::Terminal,
        bell: false,
        kind: TabKind::Terminal,
    };
    let mut sidebar = SidebarView {
        rows: rows(),
        ..SidebarView::default()
    };
    sidebar.filter = RowFilter::new(text, status).apply(&mut sidebar.rows);
    let state = ChromeState {
        tabs: vec![tab; 4],
        sidebar_open: true,
        sidebar,
        ..ChromeState::default()
    };
    let layout = ChromeLayout::compute((1280.0, 800.0), 4, true);
    let mut c = RecordingCanvas::new(1.0);
    let search = FieldView {
        field: &field,
        last: None,
        focused,
    };
    assert!(draw_sidebar(&mut c, &layout, &state, &search).is_some());
    (state, c)
}

#[test]
fn the_control_shows_the_counts() {
    let (_, c) = drawn("", StatusFilter::All, false);
    assert!(c.has_text("4") && c.has_text("2"));
    for label in ["All", "Waiting", "Working"] {
        assert!(c.has_text(label), "{label}");
    }
    for label in ["Waiting", "Working"] {
        let op = c.texts_of(label).next().expect(label);
        assert!(matches!(op, Op::Text { c, style: TextStyle::Body, .. } if *c == LABEL));
    }
    // Nothing is counted when no session is in that state.
    let (_, c) = drawn("cargo", StatusFilter::All, false);
    assert!(c.has_text("1") && !c.has_text("0"));
}

#[test]
fn the_chip_goes_while_the_field_is_in_use() {
    let (_, c) = drawn("", StatusFilter::All, false);
    assert!(c.has_text("/") && c.has_text("Search agents"));
    let (_, c) = drawn("", StatusFilter::All, true);
    assert!(!c.has_text("/") && c.has_text("Search agents"));
    let (_, c) = drawn("cargo", StatusFilter::All, false);
    assert!(!c.has_text("/") && c.has_text("cargo") && !c.has_text("Search agents"));
}

#[test]
fn a_filter_that_leaves_nothing_says_so() {
    let (_, c) = drawn("nothing", StatusFilter::All, true);
    assert!(c.has_text("No sessions match") && !c.has_text("No agents running"));
}

#[test]
fn the_hidden_rows_are_neither_drawn_nor_hit() {
    let (state, c) = drawn("review", StatusFilter::All, false);
    assert!(c.has_text("Review") && !c.has_text("cargo test"));
    let layout = ChromeLayout::compute((1280.0, 800.0), 4, true);
    let parts = layout.sidebar_parts.expect("parts");
    // The first row is now the one left, under its folder's header.
    let first = (parts.list.x + 50.0, parts.list.y + 28.0 + 10.0);
    let hit = layout.hit(&state, first);
    assert!(
        matches!(hit, Some(ChromeHit::SessionRow { tab: 2, .. })),
        "{hit:?}"
    );
}

#[test]
fn every_segment_answers_where_it_is() {
    let layout = ChromeLayout::compute((1280.0, 800.0), 1, true);
    let state = ChromeState::default();
    for (status, _) in SEGMENTS {
        let hit = ChromeHit::Status(status);
        let r = layout.button_rect(hit, 0).expect("segment");
        let center = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        assert_eq!(layout.hit(&state, center), Some(hit));
    }
}
