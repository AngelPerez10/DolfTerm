use dolf_ui::StatusFilter;
use std::time::Instant;

use dolf_render::LogoId;
use dolf_ui::PaneId;
use dolf_ui::RowStatus;

use super::actions::session_rows;
use super::press::Action;
use super::*;

const LEFT: MouseButton = MouseButton::Left;
const MIDDLE: MouseButton = MouseButton::Middle;

#[test]
fn a_press_in_the_pane_owns_the_button_until_released() {
    let mut c = Chrome::new();
    assert!(c.on_down(LEFT, true, None).terminal);
    // Dragged into the title bar: still the terminal's, and no hover.
    let moved = c.on_move(false, Some(ChromeHit::Tab(0)));
    assert!(moved.terminal && !moved.redraw);
    // Released over a tab: the drag ends, no click on the tab.
    let up = c.on_up(LEFT, false, Some(ChromeHit::Tab(0)));
    assert_eq!(up, Routed::terminal());
    // Now the chrome gets the pointer again.
    let moved = c.on_move(false, Some(ChromeHit::Tab(0)));
    assert!(!moved.terminal && moved.redraw);
}

#[test]
fn a_click_acts_on_release_over_the_same_element() {
    let mut c = Chrome::new();
    assert_eq!(
        c.on_down(LEFT, false, Some(ChromeHit::Tab(1))),
        Routed::default()
    );
    assert_eq!(
        c.on_up(LEFT, false, Some(ChromeHit::Tab(1))).action,
        Some(Action::Activate { tab: 1, pane: None })
    );
    // Released elsewhere: nothing.
    c.on_down(LEFT, false, Some(ChromeHit::NewTab));
    assert_eq!(c.on_up(LEFT, false, Some(ChromeHit::Tab(0))).action, None);
    c.on_down(LEFT, false, Some(ChromeHit::NewTab));
    assert_eq!(c.on_up(LEFT, true, None).action, None);
    // A release without a press does nothing.
    assert_eq!(c.on_up(LEFT, false, Some(ChromeHit::NewTab)).action, None);
}

#[test]
fn every_element_has_its_action() {
    let cases = [
        (
            LEFT,
            ChromeHit::Tab(2),
            Some(Action::Activate { tab: 2, pane: None }),
        ),
        (LEFT, ChromeHit::TabClose(2), Some(Action::Close(2))),
        (MIDDLE, ChromeHit::Tab(3), Some(Action::Close(3))),
        (MIDDLE, ChromeHit::TabClose(3), Some(Action::Close(3))),
        (LEFT, ChromeHit::NewTab, Some(Action::NewTab)),
        (LEFT, ChromeHit::NewSession, Some(Action::NewTab)),
        (LEFT, ChromeHit::SidebarToggle, Some(Action::ToggleSidebar)),
        (
            LEFT,
            ChromeHit::SessionRow {
                tab: 4,
                pane: PaneId(7),
            },
            Some(Action::Activate {
                tab: 4,
                pane: Some(PaneId(7)),
            }),
        ),
        (LEFT, ChromeHit::Usage, Some(Action::Usage)),
        (MIDDLE, ChromeHit::Usage, None),
        (LEFT, ChromeHit::Folder, Some(Action::ChooseFolder)),
        (MIDDLE, ChromeHit::Folder, None),
        (
            LEFT,
            ChromeHit::Status(StatusFilter::Waiting),
            Some(Action::Filter(StatusFilter::Waiting)),
        ),
        (LEFT, ChromeHit::Caption(CaptionButton::Close), None),
        (MIDDLE, ChromeHit::NewTab, None),
        (MouseButton::Right, ChromeHit::Tab(0), None),
    ];
    for (button, hit, want) in cases {
        let mut c = Chrome::new();
        c.on_down(button, false, Some(hit));
        assert_eq!(c.on_up(button, false, Some(hit)).action, want, "{hit:?}");
    }
}

#[test]
fn each_row_of_a_tab_is_its_own_hover() {
    let mut c = Chrome::new();
    let row = |pane| ChromeHit::SessionRow {
        tab: 0,
        pane: PaneId(pane),
    };
    assert!(c.on_move(false, Some(row(1))).redraw);
    assert!(!c.on_move(false, Some(row(1))).redraw);
    // The next row of the same tab is another hover.
    assert!(c.on_move(false, Some(row(2))).redraw);
    // A press and release on it activates the tab and focuses that pane.
    c.on_down(LEFT, false, Some(row(2)));
    assert_eq!(
        c.on_up(LEFT, false, Some(row(2))).action,
        Some(Action::Activate {
            tab: 0,
            pane: Some(PaneId(2))
        })
    );
    // Released over the other row of the tab: nothing.
    c.on_down(LEFT, false, Some(row(2)));
    assert_eq!(c.on_up(LEFT, false, Some(row(1))).action, None);
}

#[test]
fn a_new_press_needs_every_button_free() {
    let mut c = Chrome::new();
    assert!(c.is_free());
    c.on_down(LEFT, true, None);
    assert!(!c.is_free());
    c.on_up(LEFT, true, None);
    assert!(c.is_free());
    c.on_down(LEFT, false, Some(ChromeHit::NewTab));
    assert!(!c.is_free());
    c.on_cancel();
    assert!(c.is_free());
}

#[test]
fn hover_redraws_only_when_it_changes() {
    let mut c = Chrome::new();
    assert!(c.on_move(false, Some(ChromeHit::Tab(0))).redraw);
    for _ in 0..20 {
        assert!(!c.on_move(false, Some(ChromeHit::Tab(0))).redraw);
    }
    assert!(c.on_move(false, Some(ChromeHit::TabClose(0))).redraw);
    // Into the pane: the hover ends and the terminal gets the move.
    let moved = c.on_move(true, None);
    assert!(moved.redraw && moved.terminal);
    assert!(!c.on_move(true, None).redraw);
}

#[test]
fn the_search_box_is_no_hover() {
    let mut c = Chrome::new();
    assert!(!c.on_move(false, Some(ChromeHit::Search)).redraw);
    for hit in [
        ChromeHit::NewTab,
        ChromeHit::Folder,
        ChromeHit::Status(StatusFilter::Waiting),
        ChromeHit::Usage,
    ] {
        assert!(c.on_move(false, Some(hit)).redraw, "{hit:?}");
        assert!(!c.on_move(false, Some(hit)).redraw, "{hit:?}");
    }
    // Off a button onto it: the hover ends once.
    assert!(c.on_move(false, Some(ChromeHit::Search)).redraw);
    assert!(!c.on_move(false, Some(ChromeHit::Search)).redraw);
}

#[test]
fn leaving_the_client_area_ends_the_client_hover_only() {
    let mut c = Chrome::new();
    c.on_move(false, Some(ChromeHit::Tab(0)));
    assert!(c.on_leave().redraw);
    assert!(!c.on_leave().redraw);
    assert!(c.on_caption_hover(Some(CaptionButton::Close)));
    assert!(!c.on_leave().redraw, "the window owns the caption hover");
    assert!(!c.on_caption_hover(Some(CaptionButton::Close)));
    assert!(c.on_caption_hover(None));
    // A caption `None` does not end a client hover.
    c.on_move(false, Some(ChromeHit::NewTab));
    assert!(!c.on_caption_hover(None));
    assert!(!c.on_move(false, Some(ChromeHit::NewTab)).redraw);
}

#[test]
fn a_removed_tab_forgets_the_press_on_its_index() {
    let mut c = Chrome::new();
    // Pressed on tab 2's close glyph; tab 1 closes before the release, so index 2 is now
    // the neighbour.
    c.on_move(false, Some(ChromeHit::TabClose(2)));
    c.on_down(LEFT, false, Some(ChromeHit::TabClose(2)));
    c.on_tab_removed();
    assert_eq!(
        c.on_up(LEFT, false, Some(ChromeHit::TabClose(2))).action,
        None
    );
    assert_eq!(c.hover, None);
    // The next move finds the hover again.
    assert!(c.on_move(false, Some(ChromeHit::Tab(2))).redraw);
    // A caption hover is the window's and stays.
    c.on_caption_hover(Some(CaptionButton::Close));
    c.on_tab_removed();
    assert_eq!(c.hover, Some(ChromeHit::Caption(CaptionButton::Close)));
}

#[test]
fn a_terminal_cancel_returns_the_buttons_to_the_router() {
    let mut c = Chrome::new();
    assert!(c.on_down(LEFT, true, None).terminal);
    // The tab is left (another one activated) with the button still down.
    c.on_terminal_cancel();
    assert!(!c.terminal_held());
    // The stale release goes nowhere, and moves over the chrome hover again.
    assert_eq!(
        c.on_up(LEFT, false, Some(ChromeHit::NewTab)),
        Routed::default()
    );
    assert!(c.on_move(false, Some(ChromeHit::NewTab)).redraw);
}

#[test]
fn sidebar_rows_only_for_terminal_tabs() {
    use super::super::tabs::{TabContent, Tabs};
    use super::super::views::NewSessionState;
    let grid = dolf_term::GridSize::new(80, 24);
    let mut tabs = Tabs::default();
    let _ = tabs.new_tab(grid);
    let _ = tabs.new_view(TabContent::NewSession(NewSessionState::new(
        std::path::PathBuf::from(r"C:\dev"),
    )));
    let _ = tabs.new_tab(grid);
    let rows = session_rows(&tabs, Instant::now(), 0);
    let indices: Vec<usize> = rows.iter().map(|r| r.tab).collect();
    assert_eq!(indices, [0, 2]);
}

#[test]
fn rows_carry_their_pane() {
    use super::super::tabs::Tabs;
    use super::super::tabs::tests::add_pane;
    let grid = dolf_term::GridSize::new(80, 24);
    let mut tabs = Tabs::default();
    let a = tabs.new_tab(grid).unwrap();
    let b = tabs.new_tab(grid).unwrap();
    let first = tabs.get(a).unwrap().focused_pane_id().unwrap();
    let second = add_pane(&mut tabs, a);
    let other = tabs.get(b).unwrap().focused_pane_id().unwrap();
    let rows = session_rows(&tabs, Instant::now(), 0);
    let keys: Vec<_> = rows.iter().map(|r| (r.tab, r.pane)).collect();
    assert_eq!(keys, [(0, first), (0, second), (1, other)]);
}

#[test]
fn rows_show_the_agent_logo_and_status() {
    use super::super::agents::{AgentTrack, CALM};
    use super::super::tabs::Tabs;
    fn track(tabs: &mut Tabs, id: super::super::tabs::TabId) -> &mut AgentTrack {
        &mut tabs.by_id(id).unwrap().focused_pane_mut().unwrap().agent
    }
    let grid = dolf_term::GridSize::new(80, 24);
    let t0 = Instant::now();
    let mut tabs = Tabs::default();
    let ids: Vec<_> = (0..3).filter_map(|_| tabs.new_tab(grid)).collect();
    let claude = dolf_ui::AGENTS.iter().position(|(n, _)| *n == "claude");
    let codex = dolf_ui::AGENTS.iter().position(|(n, _)| *n == "codex");
    // Tab 1: Claude working; tab 2: Codex done; tab 0: no agent.
    track(&mut tabs, ids[1]).launched_prompt("claude");
    track(&mut tabs, ids[1]).on_agent(claude, t0);
    track(&mut tabs, ids[1]).on_output(t0);
    track(&mut tabs, ids[2]).launched_prompt("codex");
    track(&mut tabs, ids[2]).on_agent(codex, t0);
    track(&mut tabs, ids[2]).on_output(t0);
    track(&mut tabs, ids[2]).on_deadline(t0 + CALM);
    let rows = session_rows(&tabs, t0, 5);
    assert_eq!(rows[0].logo, LogoId::Terminal);
    assert_eq!(rows[0].status, RowStatus::None);
    assert_eq!(rows[1].logo, LogoId::Claude);
    assert_eq!(rows[1].status, RowStatus::Working { phase: 5 });
    assert_eq!(rows[2].logo, LogoId::OpenAi);
    assert_eq!(rows[2].status, RowStatus::Done);
}

#[test]
fn the_wheel_scrolls_only_over_the_pane() {
    assert!(Chrome::on_wheel(true).terminal);
    assert!(!Chrome::on_wheel(false).terminal);
}

#[test]
fn a_cancel_forgets_every_press() {
    let mut c = Chrome::new();
    c.on_down(LEFT, true, None);
    c.on_cancel();
    assert!(!c.terminal_held());
    assert_eq!(c.on_up(LEFT, true, None), Routed::default());
    c.on_down(LEFT, false, Some(ChromeHit::NewTab));
    c.on_cancel();
    assert_eq!(c.on_up(LEFT, false, Some(ChromeHit::NewTab)).action, None);
}

#[test]
fn a_press_in_the_pane_during_a_chrome_press_does_nothing() {
    let mut c = Chrome::new();
    c.on_down(LEFT, false, Some(ChromeHit::Tab(0)));
    assert_eq!(c.on_down(MouseButton::Right, true, None), Routed::default());
    assert!(!c.terminal_held());
    // Moving over the pane while the chrome press lasts does not reach the terminal.
    assert!(!c.on_move(true, None).terminal);
}

#[test]
fn the_pane_comes_from_the_layout() {
    let mut c = Chrome::new();
    let regions = c.relayout((1920, 1200), 144, 1, false);
    // 281 DIP x 1.5, and 44 DIP and the 33 of the project bar x 1.5.
    assert_eq!(c.terminal_corner(), (422.0, 116.0));
    assert_eq!(c.terminal_size(), (1920 - 422, 1200 - 116));
    assert_eq!(regions.text_area, Some(c.terminal_rect()));
    assert!(c.in_content(422, 116) && !c.in_content(421, 116));
    // The bar is not of the terminal.
    assert!(!c.in_content(500, 115));
    c.sidebar_open = false;
    c.relayout((1920, 1200), 144, 1, false);
    assert_eq!(c.terminal_corner(), (0.0, 116.0));
}

#[test]
fn a_view_takes_the_place_of_the_bar_and_the_terminals_stay() {
    for dpi in [96, 120, 144, 168, 192] {
        let mut c = Chrome::new();
        c.relayout((1920, 1200), dpi, 2, false);
        let (terminal, bar) = (c.terminal_rect(), c.project_bar());
        let px = |dip: f32| dip * c.scale;
        assert!((px(bar.y + bar.h) - c.terminal_corner().1).abs() < 0.01);
        c.relayout((1920, 1200), dpi, 2, true);
        assert_eq!(c.terminal_rect(), terminal);
        assert!(c.in_content(terminal.x, terminal.y - 1));
        let top = c.content_px.y;
        assert!(c.in_content(terminal.x, top) && !c.in_content(terminal.x, top - 1));
        assert!(c.in_content(1919, 1199) && !c.in_content(1919, 1200));
    }
}
