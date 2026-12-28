//! The list of tabs.

use super::{grid, three};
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
