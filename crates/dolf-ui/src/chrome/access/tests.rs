use std::time::Duration;

use dolf_window::{AccessFocus, AccessNode};

use super::*;
use crate::PaneId;
use crate::access::tests::{check, only, tagged, target};
use crate::chrome::{
    FilterView, RowStatus, SessionRow, SidebarView, StatusCounts, TabKind, TabView,
};
use crate::text_field::TextField;

const CLIENT: (f32, f32) = (1280.0, 800.0);

/// A session per tab in the folder `groups[i]`; the first is an agent that works.
fn state(groups: &[&str], active: usize) -> ChromeState {
    let logo = |i| {
        if i == 0 {
            LogoId::Claude
        } else {
            LogoId::Terminal
        }
    };
    let tab = |i| TabView {
        title: format!("session {i}"),
        logo: logo(i),
        bell: false,
        kind: TabKind::Terminal,
    };
    let row = |(i, group): (usize, &&str)| SessionRow {
        tab: i,
        pane: PaneId(i as u64 + 10),
        focused: true,
        title: format!("\u{2733} session {i}"),
        logo: logo(i),
        group: (*group).to_owned(),
        age: Duration::from_secs(5),
        status: match i {
            0 => RowStatus::Working { phase: 3 },
            1 => RowStatus::Done,
            _ => RowStatus::None,
        },
    };
    ChromeState {
        tabs: (0..groups.len()).map(tab).collect(),
        active,
        sidebar_open: true,
        focused: true,
        sidebar: SidebarView {
            rows: groups.iter().enumerate().map(row).collect(),
            agents: vec![LogoId::Claude],
            filter: FilterView {
                counts: StatusCounts {
                    all: groups.len(),
                    working: 1,
                },
                ..FilterView::default()
            },
        },
        ..ChromeState::default()
    }
}

fn tree_in(client: (f32, f32), s: &ChromeState, keys: &[u64], typed: &str) -> AccessTree {
    let layout = ChromeLayout::compute(client, s.tabs.len(), s.sidebar_open);
    let mut search = TextField::single_line(100);
    search.insert(typed);
    let mut tree = AccessTree::new(layout.client);
    tree.add_chrome(&ChromeAccess {
        layout: &layout,
        state: s,
        tab_keys: keys,
        single_pane: true,
        search: FieldView {
            field: &search,
            last: None,
            focused: !typed.is_empty(),
        },
    });
    check(&tree);
    tree
}

fn tree(s: &ChromeState) -> AccessTree {
    let keys: Vec<u64> = (100..).take(s.tabs.len()).collect();
    tree_in(CLIENT, s, &keys, "")
}

fn names(nodes: &[&AccessNode]) -> Vec<String> {
    nodes.iter().map(|n| n.name.clone()).collect()
}

/// What a click on `n` hits.
fn hit_of(t: &AccessTree, n: &AccessNode) -> Option<ChromeHit> {
    match target(t, n) {
        Some(AccessTarget::Chrome(hit)) => Some(hit),
        _ => None,
    }
}

#[test]
fn the_title_bar_has_its_buttons_with_the_names_of_the_tooltips() {
    let t = tree(&state(&["dev"], 0));
    let bar = only(&t, "title-bar").id;
    let shown: Vec<_> = t
        .nodes()
        .iter()
        .filter(|n| n.parent == Some(bar))
        .map(|n| (n.name.as_str(), n.help, n.enabled))
        .collect();
    assert_eq!(
        shown,
        [
            ("Hide sidebar", "", true),
            ("Tabs", "", true),
            ("New session", "Ctrl+Shift+T", true),
            ("Agent usage", "", true),
            ("Activity", "Not available yet", false),
            ("To be defined", "Not available yet", false),
            ("Minimize", "", true),
            ("Maximize", "", true),
            ("Close", "Alt+F4", true),
        ]
    );
    let usage = only(&t, "usage");
    assert!(usage.press && hit_of(&t, usage) == Some(ChromeHit::Usage));
}

/// Any program may say in which folder the shell is, so also two that are the same or not
/// depending on who folds the case: a final sigma is another letter until it is folded as a word.
#[test]
fn every_group_of_the_sidebar_is_told_from_the_others() {
    let ids = |groups: &[&str]| -> Vec<_> {
        let t = tree(&state(groups, 0));
        tagged(&t, "session-folder").iter().map(|n| n.id).collect()
    };
    let greek = ids(&["ΟΔΟΣ", "οδος"]);
    assert_eq!(greek.len(), 2);
    assert_ne!(greek[0], greek[1]);
    assert_eq!(ids(&["Dev", "dev"]), ids(&["dEV"]), "the same group");
}

#[test]
fn a_tab_has_its_name_its_state_and_its_close_button() {
    let mut s = state(&["dev", "dev"], 1);
    s.tabs[0].bell = true;
    let t = tree(&s);
    let tabs = tagged(&t, "tab");
    assert_eq!(names(&tabs), ["session 0, bell", "session 1"]);
    assert_eq!(
        tabs.iter().map(|n| n.selected).collect::<Vec<_>>(),
        [Some(false), Some(true)]
    );
    assert!(tabs.iter().all(|n| n.role == AccessRole::Tab));
    assert_eq!(hit_of(&t, tabs[0]), Some(ChromeHit::Tab(0)));
    let close = tagged(&t, "tab-close");
    assert_eq!(close[0].parent, Some(tabs[0].id));
    assert_eq!(hit_of(&t, close[1]), Some(ChromeHit::TabClose(1)));
    assert_eq!((close[0].help, close[1].help), ("", "Ctrl+Shift+W"));
}

/// Closing the first tab leaves the second one with its id, whatever its index is now.
#[test]
fn a_tab_keeps_its_identity_when_others_go() {
    let both = tree_in(CLIENT, &state(&["a", "b"], 1), &[7, 9], "");
    let left = tree_in(CLIENT, &state(&["b"], 0), &[9], "");
    assert_eq!(tagged(&both, "tab")[1].id, tagged(&left, "tab")[0].id);
}

#[test]
fn the_tabs_that_do_not_fit_are_there_without_a_place() {
    let groups = vec!["dev"; 40];
    let t = tree(&state(&groups, 39));
    let tabs = tagged(&t, "tab");
    assert_eq!(tabs.len(), 40);
    let placed = tabs.iter().filter(|n| !n.rect.is_empty()).count();
    assert!(placed > 1 && placed < 40, "{placed} placed");
    assert!(!tabs[39].rect.is_empty(), "the active one is shown");
}

#[test]
fn the_sidebar_says_the_folder_the_agent_and_what_it_does() {
    let t = tree(&state(&["dev", "web", "DEV"], 1));
    let folders = tagged(&t, "session-folder");
    assert_eq!(names(&folders), ["dev", "web"]);
    let sessions = tagged(&t, "session");
    assert_eq!(
        names(&sessions),
        [
            "session 0, claude, Working",
            "\u{2733} session 2",
            "\u{2733} session 1, Done"
        ]
    );
    assert_eq!(sessions[1].parent, Some(folders[0].id));
    assert_eq!(
        sessions.iter().map(|n| n.selected).collect::<Vec<_>>(),
        [Some(false), Some(false), Some(true)]
    );
    let row = ChromeHit::SessionRow {
        tab: 2,
        pane: PaneId(12),
    };
    assert_eq!(hit_of(&t, sessions[1]), Some(row));
}

/// The spinner turns several times a second: nothing of that is news for a client.
#[test]
fn the_spinner_does_not_change_the_tree() {
    let mut s = state(&["dev"], 0);
    let before = tree(&s).into_nodes();
    s.sidebar.rows[0].status = RowStatus::Working { phase: 4 };
    s.sidebar.rows[0].age = Duration::from_secs(600);
    assert_eq!(before, tree(&s).into_nodes());
}

#[test]
fn the_status_segments_are_choices_with_their_counts() {
    let mut s = state(&["dev", "dev"], 0);
    s.sidebar.filter.selected = StatusFilter::Working;
    let t = tree(&s);
    let shown: Vec<_> = ["status-all", "status-waiting", "status-working"]
        .iter()
        .map(|tag| only(&t, tag))
        .map(|n| (n.name.as_str(), n.enabled, n.selected))
        .collect();
    assert_eq!(
        shown,
        [
            ("All 2", true, Some(false)),
            ("Waiting", false, Some(false)),
            ("Working 1", true, Some(true)),
        ]
    );
    assert_eq!(only(&t, "status-waiting").help, "Available in Phase 4");
}

#[test]
fn the_search_box_has_its_text_and_the_focus() {
    let t = tree_in(CLIENT, &state(&["dev"], 0), &[1], "cla");
    let search = only(&t, "sidebar-search");
    assert_eq!(search.name, "Search agents");
    let value = search.value.as_ref().unwrap();
    assert!(value.text == "cla" && value.editable);
    assert_eq!(search.focus, AccessFocus::Has);
    assert_eq!(hit_of(&t, search), Some(ChromeHit::Search));
}

#[test]
fn an_empty_list_says_why() {
    let mut s = state(&["dev"], 0);
    s.sidebar.rows.clear();
    let note = |s: &ChromeState| only(&tree(s), "sessions-note").name.clone();
    assert!(note(&s).starts_with("No agents running. Start Claude Code"));
    s.sidebar.filter.hidden = 1;
    assert_eq!(note(&s), "No sessions match");
}

#[test]
fn a_closed_sidebar_is_not_there() {
    let mut s = state(&["dev"], 0);
    s.sidebar_open = false;
    let t = tree(&s);
    assert_eq!(only(&t, "sidebar-toggle").name, "Show sidebar");
    assert!(tagged(&t, "sidebar").is_empty() && tagged(&t, "session").is_empty());
}

/// Down to the smallest window, and past it: what does not fit has no place, and nothing sticks
/// out of what holds it (`check`).
#[test]
fn it_holds_in_any_window() {
    let groups = vec!["dev", "web", "dev", "api", "api", "x", "y", "z"];
    let keys: Vec<u64> = (0..8).collect();
    for client in [(640.0, 400.0), (300.0, 200.0), (100.0, 60.0), (0.0, 0.0)] {
        for open in [true, false] {
            let mut s = state(&groups, 7);
            s.sidebar_open = open;
            let t = tree_in(client, &s, &keys, "");
            assert_eq!(tagged(&t, "tab").len(), 8);
        }
    }
}

/// What is pressed through a client is what is under the pointer in the middle of the element.
#[test]
fn an_element_and_the_pointer_hit_the_same() {
    let s = state(&["dev", "web", "dev"], 1);
    let layout = ChromeLayout::compute(CLIENT, 3, true);
    let t = tree(&s);
    let mut seen = 0;
    for n in t.nodes().iter().filter(|n| !n.rect.is_empty()) {
        // The close glyph of a tab answers only on the active one and under the pointer.
        if n.tag == "tab-close" && n.help.is_empty() {
            continue;
        }
        if let Some(hit) = hit_of(&t, n) {
            let middle = (n.rect.x + n.rect.w / 2.0, n.rect.y + n.rect.h / 2.0);
            assert_eq!(layout.hit(&s, middle), Some(hit), "{}", n.tag);
            seen += 1;
        }
    }
    assert!(seen > 15, "{seen}");
}
