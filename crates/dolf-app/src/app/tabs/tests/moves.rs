//! Dropping a pane on another one.

use dolf_ui::{FocusDir, PaneId, SplitDir};
use dolf_window::RectPx;

use super::{area, cell, side_by_side};
use crate::app::tabs::moves::{Landing, dropped, landing};
use crate::app::tabs::*;

const SPACE: (i32, i32) = (1601, 800);

#[test]
fn the_edges_of_a_pane_are_its_sides_and_the_middle_swaps() {
    let space = area(SPACE.0, SPACE.1);
    let (tabs, a, left, right) = side_by_side(space);
    let term = tabs.get(a).unwrap().terminal().unwrap();
    let layout = term.layout(space);
    // The right pane goes from 801 to 1600, and the nearest edge counts.
    for (p, lands) in [
        ((805, 400), Landing::Beside(right, FocusDir::Left)),
        ((1000, 400), Landing::Beside(right, FocusDir::Left)),
        ((1001, 400), Landing::Swap(right)),
        ((1200, 400), Landing::Swap(right)),
        ((1400, 400), Landing::Swap(right)),
        ((1401, 400), Landing::Beside(right, FocusDir::Right)),
        ((1200, 199), Landing::Beside(right, FocusDir::Up)),
        ((1200, 200), Landing::Swap(right)),
        ((1200, 600), Landing::Beside(right, FocusDir::Down)),
        ((820, 10), Landing::Beside(right, FocusDir::Up)),
        ((810, 40), Landing::Beside(right, FocusDir::Left)),
    ] {
        assert_eq!(landing(&layout, left, p), Some(lands), "{p:?}");
    }
    // Over itself, the separator, and out of the panes.
    for p in [(400, 400), (800, 400), (-5, 400), (1700, 400), (900, 900)] {
        assert_eq!(landing(&layout, left, p), None, "{p:?}");
    }
}

#[test]
fn it_lands_where_it_says() {
    let space = area(SPACE.0, SPACE.1);
    let (mut tabs, a, left, right) = side_by_side(space);
    let new = tabs.next_pane_id();
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    let halves = (right, new);
    assert_eq!(
        term.split(halves, SplitDir::Down, space, cell(), 96),
        Ok(())
    );
    // [left | [right / new]]: the left one, to the bottom of the last one.
    let (tree, place) = dropped(term, left, (1200, 790), space, cell(), 96).unwrap();
    assert_eq!(tree.leaves(), [right, new, left]);
    let after = tree.layout(space, SEPARATOR_PX).panes;
    assert!(after.contains(&(left, place)));
    assert_eq!((place.x, place.w), (0, SPACE.0), "the others grow");
    // It is still where it was until it is dropped.
    assert_eq!(term.tree.leaves(), [left, right, new]);
}

#[test]
fn a_drop_that_changes_nothing_is_none() {
    let space = area(SPACE.0, SPACE.1);
    let (tabs, a, left, right) = side_by_side(space);
    let term = tabs.get(a).unwrap().terminal().unwrap();
    let drop = |pane, p| dropped(term, pane, p, space, cell(), 96);
    // It is to the left of that one already.
    assert!(drop(left, (805, 400)).is_none());
    assert!(drop(right, (795, 400)).is_none());
    assert!(drop(left, (300, 400)).is_none(), "over itself");
    // At its other side, or in the middle, they change places.
    for p in [(1595, 400), (1200, 400)] {
        let (tree, place) = drop(left, p).unwrap();
        assert_eq!(tree.leaves(), [right, left]);
        let there = RectPx {
            x: 801,
            y: 0,
            w: 800,
            h: 800,
        };
        assert_eq!(place, there);
    }
    assert!(drop(PaneId(999), (1200, 400)).is_none(), "one that is gone");
}

/// The least a pane may have holds here too, but not for a swap: those sizes are there already.
#[test]
fn a_pane_does_not_go_where_it_has_no_room() {
    // 20 columns need 180 px: each half has them, and a quarter does not.
    let space = area(500, 300);
    let (mut tabs, a, _, right) = side_by_side(space);
    let new = tabs.next_pane_id();
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    let halves = (right, new);
    assert_eq!(
        term.split(halves, SplitDir::Down, space, cell(), 96),
        Ok(())
    );
    let drop = |pane, p| dropped(term, pane, p, space, cell(), 96);
    // To the left of the left one: a quarter of the width.
    assert!(drop(new, (3, 150)).is_none());
    // Under it there is room.
    assert!(drop(new, (120, 295)).is_some());
    assert!(drop(new, (120, 150)).is_some(), "a swap always has");
}
