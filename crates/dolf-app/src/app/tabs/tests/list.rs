//! The list of tabs.

use std::time::Instant;

use dolf_term::Progress;

use super::{grid, pane, three};
use crate::app::tabs::list::{MAX_TABS, Tabs};
use crate::app::tabs::*;

fn active(tabs: &Tabs) -> TabId {
    tabs.active().unwrap().id
}

#[test]
fn closing_active_tab_activates_right_neighbour() {
    let (mut tabs, [a, b, c]) = three();
    assert!(tabs.activate(1));
    assert_eq!(active(&tabs), b);
    assert!(tabs.close(b).is_empty(), "b never had a session");
    assert_eq!(active(&tabs), c);
    let _ = tabs.close(c);
    assert_eq!(active(&tabs), a, "the last tab falls back to its left");
    let _ = tabs.close(a);
    assert!(tabs.active().is_none());
    assert!(tabs.is_empty());
}

#[test]
fn closing_another_tab_keeps_the_active_one() {
    let (mut tabs, [a, b, c]) = three();
    assert!(tabs.activate(2));
    let _ = tabs.close(a);
    assert_eq!(active(&tabs), c);
    assert!(tabs.activate(0));
    let _ = tabs.close(c);
    assert_eq!(active(&tabs), b);
    assert!(tabs.close(c).is_empty(), "already closed");
    assert_eq!(tabs.len(), 1);
}

#[test]
fn close_returns_the_session() {
    let (mut tabs, [a, ..]) = three();
    tabs.by_id(a).unwrap().focused_pane_mut().unwrap().session = Some(SessionId(7));
    assert!(tabs.by_session(SessionId(7)).is_some());
    assert_eq!(tabs.close(a), [SessionId(7)]);
    assert!(tabs.by_session(SessionId(7)).is_none());
}

#[test]
fn tabs_are_capped_at_32() {
    let mut tabs = Tabs::default();
    let ids: Vec<_> = (0..MAX_TABS).map(|_| tabs.new_tab(grid())).collect();
    assert!(ids.iter().all(Option::is_some));
    assert_eq!(tabs.len(), 32);
    assert_eq!(tabs.new_tab(grid()), None);
    assert_eq!(tabs.len(), 32);
    // Ids are never reused.
    let _ = tabs.close(ids[0].unwrap());
    let again = tabs.new_tab(grid()).unwrap();
    assert!(ids.iter().all(|id| *id != Some(again)));
}

#[test]
fn next_and_prev_wrap() {
    let (mut tabs, _) = three();
    assert!(tabs.activate(2));
    tabs.next();
    assert_eq!(tabs.active_index(), 0);
    tabs.prev();
    assert_eq!(tabs.active_index(), 2);
    tabs.prev();
    assert_eq!(tabs.active_index(), 1);
    assert!(!tabs.activate(3));
    assert_eq!(tabs.active_index(), 1);
}

#[test]
fn a_turn_that_ends_shows_even_if_another_starts() {
    let (mut tabs, ids) = three();
    let [a, b, _] = ids.map(|id| pane(&tabs, id));
    let report = |tabs: &mut Tabs, tab: usize, busy: bool| {
        let progress = if busy {
            Progress::Indeterminate
        } else {
            Progress::Clear
        };
        let agent = &mut tabs.pane_mut(ids[tab], pane(tabs, ids[tab])).unwrap().agent;
        agent.on_progress(progress, Instant::now());
    };
    for id in [a, b] {
        let tab = tabs.tab_of(id).unwrap();
        let agent = &mut tabs.pane_mut(tab, id).unwrap().agent;
        agent.on_agent(Some(0), Instant::now());
    }
    assert!(!tabs.ended_turn(&tabs.working()));
    report(&mut tabs, 0, true);
    let before = tabs.working();
    assert_eq!(before, [a]);
    assert!(!tabs.ended_turn(&before));
    // In the same wake one ends and the other starts: as many as before.
    report(&mut tabs, 0, false);
    report(&mut tabs, 1, true);
    assert_eq!(tabs.working(), [b]);
    assert!(tabs.ended_turn(&before));
    // Closing its tab ends it too.
    let before = tabs.working();
    let _ = tabs.close(ids[1]);
    assert!(tabs.ended_turn(&before));
}

#[test]
fn a_tab_that_moves_is_still_the_active_one_or_not() {
    let (mut tabs, [a, b, c]) = three();
    let order = |tabs: &Tabs| tabs.iter().map(|tab| tab.id).collect::<Vec<_>>();
    assert!(tabs.activate(0));
    assert!(tabs.move_tab(a, 2));
    assert_eq!((order(&tabs), active(&tabs)), (vec![b, c, a], a));
    // Another one passes over the active tab.
    assert!(tabs.move_tab(b, 2));
    assert_eq!((order(&tabs), active(&tabs)), (vec![c, a, b], a));
    assert_eq!(tabs.active_index(), 1);
    // To where it is, past the end, and one that is gone.
    assert!(!tabs.move_tab(a, 1));
    assert!(tabs.move_tab(c, 99));
    assert_eq!((order(&tabs), active(&tabs)), (vec![a, b, c], a));
    let _ = tabs.close(b);
    assert!(!tabs.move_tab(b, 0));
    assert_eq!((order(&tabs), active(&tabs)), (vec![a, c], a));
}
