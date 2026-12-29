//! The header and the content of a pane, and a pane with the whole tab.

use dolf_ui::{NoSplit, PaneId, SplitDir};
use dolf_window::RectPx;

use super::{add_pane, area, cell, side_by_side};
use crate::app::tabs::place::split_header;
use crate::app::tabs::tab::TerminalTab;
use crate::app::tabs::*;

fn rects(term: &TerminalTab, id: PaneId) -> (RectPx, RectPx) {
    let pane = term.pane(id).unwrap();
    (pane.header, pane.rect)
}

#[test]
fn the_header_takes_the_top_of_the_pane_at_every_scale() {
    let leaf = RectPx {
        x: 300,
        y: 50,
        w: 500,
        h: 400,
    };
    for (dpi, h) in [(96, 32), (120, 40), (144, 48), (168, 56), (192, 64)] {
        let (header, content) = split_header(leaf, dpi);
        assert_eq!(header, RectPx { h, ..leaf }, "{dpi}");
        assert_eq!((content.x, content.w), (leaf.x, leaf.w));
        assert_eq!((content.y, content.h), (50 + h, 400 - h), "{dpi}");
    }
    // A window made as small as it can be.
    for h in [0, 10, 32] {
        let (header, content) = split_header(RectPx { h, ..leaf }, 96);
        assert_eq!((header.h, content.h, content.y), (h, 0, 50 + h));
    }
    let grid = leaf_grid(leaf, cell(), 96).unwrap();
    // 480 px of 8, and 400 - 32 - 20 of 16.
    assert_eq!((grid.cols, grid.rows), (60, 21));
}

#[test]
fn the_maximized_pane_has_the_whole_tab_and_the_others_keep_their_size() {
    let space = area(801, 600);
    let (mut tabs, a, left, right) = side_by_side(space);
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    let (before_left, before_right) = (rects(term, left), rects(term, right));
    term.set_maximized(true);
    term.place(space, 96);
    assert_eq!(rects(term, right), split_header(space, 96));
    assert_eq!(rects(term, left), before_left);
    let seen: Vec<_> = term.visible().map(|pane| pane.id).collect();
    assert_eq!(seen, [right]);
    assert!(term.is_visible(right) && !term.is_visible(left));
    assert_eq!(term.layout(space).separators.len(), 0);
    // It follows the window, and what is behind does not.
    let bigger = area(1201, 700);
    term.place(bigger, 96);
    assert_eq!(rects(term, right), split_header(bigger, 96));
    assert_eq!(rects(term, left), before_left);
    // Restored, everything is where it was.
    term.set_maximized(false);
    term.place(space, 96);
    assert_eq!(
        (rects(term, left), rects(term, right)),
        (before_left, before_right)
    );
}

#[test]
fn going_to_another_pane_restores_the_maximized_one() {
    let space = area(1600, 600);
    let (mut tabs, a, left, right) = side_by_side(space);
    let new = tabs.next_pane_id();
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    term.set_maximized(true);
    // It has the focus already.
    assert!(term.focus(right) && term.is_maximized());
    assert!(!term.focus(PaneId(999)) && term.is_maximized());
    assert!(term.focus(left) && !term.is_maximized());

    // So does a split, unless it is refused. It is of its place among the others.
    term.set_maximized(true);
    let refused = term.split((left, new), SplitDir::Down, area(1600, 200), cell(), 96);
    assert_eq!(refused, Err(NoSplit::NoRoom));
    assert!(term.is_maximized());
    assert_eq!(
        term.split((left, new), SplitDir::Right, space, cell(), 96),
        Ok(())
    );
    assert!(!term.is_maximized());
    assert_eq!(term.tree.leaves(), [left, new, right]);
}

#[test]
fn a_pane_that_closes_leaves_no_other_hidden() {
    let (mut tabs, a, left, right) = side_by_side(area(100_000, 4000));
    let third = add_pane(&mut tabs, a);
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    // One behind ends by itself: what is seen stays.
    term.set_maximized(true);
    term.remove(third).unwrap();
    assert!(term.is_maximized());
    // The only one left has nothing to be over of.
    term.remove(left).unwrap();
    assert!(!term.is_maximized());
    term.set_maximized(true);
    assert!(!term.is_maximized() && term.is_visible(right));

    // The maximized one ends: its sibling takes the focus, and all are seen.
    let new = add_pane(&mut tabs, a);
    let _ = add_pane(&mut tabs, a);
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    assert!(term.focus(new));
    term.set_maximized(true);
    term.remove(new).unwrap();
    assert!(!term.is_maximized());
    assert_eq!(term.visible().count(), 2);
}

/// Splitting a pane that has not the focus leaves the others as they are.
#[test]
fn any_pane_can_be_split() {
    let space = area(1600, 600);
    let (mut tabs, a, left, right) = side_by_side(space);
    let new = tabs.next_pane_id();
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    assert_eq!(term.no_split(left, SplitDir::Down, space, cell(), 96), None);
    let before = rects(term, right);
    assert_eq!(
        term.split((left, new), SplitDir::Down, space, cell(), 96),
        Ok(())
    );
    term.place(space, 96);
    assert_eq!(rects(term, right), before);
    assert_eq!(term.focused, right);
    let ((top, _), (bottom, _)) = (rects(term, left), rects(term, new));
    assert_eq!((top.x, top.w), (bottom.x, bottom.w));
    assert!(bottom.y > top.y);
    // One that is gone.
    let gone = term.split((PaneId(999), new), SplitDir::Down, space, cell(), 96);
    assert_eq!(gone, Err(NoSplit::NoRoom));
}
