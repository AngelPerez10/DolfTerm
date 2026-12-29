//! Tabs with several panes.

use dolf_ui::Composition;
use dolf_ui::MIN_COLS;
use dolf_ui::NoSplit;
use dolf_ui::PaneTree;
use dolf_ui::SplitDir;
use dolf_window::RectPx;

use super::{add_pane, area, cell, pane, side_by_side, three};
use crate::app::chrome::Chrome;
use crate::app::tabs::list::Tabs;
use crate::app::tabs::pane::{enter_state, leave_state};
use crate::app::tabs::split::take_pane;
use crate::app::tabs::*;

#[test]
fn a_split_keeps_the_tree_and_the_panes_in_step() {
    let (mut tabs, [a, b, _]) = three();
    let first = pane(&tabs, a);
    let second = add_pane(&mut tabs, a);
    let term = tabs.get(a).unwrap().terminal().unwrap();
    assert_eq!(term.tree.leaves(), [first, second]);
    assert_eq!(term.panes.len(), 2);
    assert_eq!(term.focused, first, "a split does not move the focus");
    // 350 px: a 174 px half holds 21 cells of 8 px, but only 19 inside the 10 px padding.
    let (id, only) = (tabs.next_pane_id(), pane(&tabs, b));
    let small = tabs.by_id(b).unwrap().terminal_mut().unwrap();
    let mut split = |dir, space| small.split((only, id), dir, space, cell(), 96);
    let no_room = Err(NoSplit::NoRoom);
    assert_eq!(split(SplitDir::Right, area(350, 600)), no_room);
    // The header, 5 rows of 16 px and the padding: 132 px per half and the separator.
    assert_eq!(split(SplitDir::Down, area(600, 264)), no_room);
    assert_eq!(split(SplitDir::Down, area(600, 265)), Ok(()));
    assert_eq!((small.tree.len(), small.panes.len()), (2, 1 + 1));
    // At most eight panes.
    for _ in 2..dolf_ui::MAX_PANES {
        let _ = add_pane(&mut tabs, a);
    }
    let id = tabs.next_pane_id();
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    let space = area(4000, 4000);
    let limit = Some(NoSplit::PaneLimit);
    assert_eq!(
        term.no_split(first, SplitDir::Down, space, cell(), 96),
        limit
    );
    let refused = term.split((first, id), SplitDir::Down, space, cell(), 96);
    assert_eq!(refused.err(), limit);
    assert_eq!(term.panes.len(), dolf_ui::MAX_PANES);
    // Removing keeps them in step; the focus moves only off a removed focused pane.
    let removed = term.remove(second).unwrap();
    assert_eq!(removed.id, second);
    assert_eq!(term.focused, first);
    assert_eq!(term.panes.len(), term.tree.len());
    assert!(term.pane(second).is_none() && !term.tree.contains(second));
}

#[test]
fn removing_the_focused_pane_focuses_its_sibling() {
    let (mut tabs, [a, ..]) = three();
    let first = pane(&tabs, a);
    let second = add_pane(&mut tabs, a);
    assert!(tabs.focus(0, second));
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    assert_eq!(term.remove(second).map(|p| p.id), Some(second));
    assert_eq!(term.focused, first);
    assert!(term.remove(first).is_none(), "the last pane stays");
    assert!(term.remove(PaneId(999)).is_none());
    assert_eq!((term.tree.len(), term.panes.len()), (1, 1));
}

#[test]
fn closing_a_pane_mid_drag_cancels_cleanly() {
    use dolf_term::Side;
    use dolf_ui::{CellHit, PointerContext};
    use dolf_window::{KeyMods, MouseButton};

    let (mut tabs, [a, ..]) = three();
    let first = pane(&tabs, a);
    let second = add_pane(&mut tabs, a);
    assert!(tabs.focus(0, second));
    let mut chrome = Chrome::new();
    // A press in the focused pane: the button is the terminal's, which starts a selection.
    assert!(chrome.on_down(MouseButton::Left, true, None).terminal);
    let ctx = PointerContext {
        modes: dolf_term::MouseModes::default(),
        has_selection: false,
        rows: 24,
    };
    let at = CellHit {
        row: 0,
        col: 0,
        side: Side::Left,
    };
    let pointer = &mut tabs.focused_pane_mut().unwrap().pointer;
    let started = pointer.on_down(MouseButton::Left, at, KeyMods::default(), 1, &ctx);
    assert_eq!(started.len(), 1, "a selection starts");
    assert!(chrome.terminal_held());
    // The pane closes with the button still down.
    let taken = take_pane(&mut tabs, &mut chrome, a, second).unwrap();
    assert!(taken.refocused);
    assert_eq!(tabs.focused_pane().unwrap().id, first);
    assert!(!chrome.terminal_held(), "the button is the router's again");
    assert!(
        tabs.focused_pane_mut().unwrap().pointer.cancel().is_empty(),
        "the sibling holds no press"
    );
    // The release of the cancelled press reaches no terminal.
    assert!(!chrome.on_up(MouseButton::Left, true, None).terminal);
    // The last pane is never taken out: closing it closes the tab.
    assert!(take_pane(&mut tabs, &mut chrome, a, first).is_none());
    assert_eq!(tabs.get(a).unwrap().panes().len(), 1);
}

fn pane_ids(tabs: &Tabs, tab: TabId) -> Vec<PaneId> {
    tabs.get(tab).unwrap().terminal().unwrap().tree.leaves()
}

#[test]
fn by_session_finds_the_pane() {
    let (mut tabs, [_, b, _]) = three();
    assert!(tabs.activate(1));
    let pane = tabs.focused_pane().unwrap().id;
    assert_eq!(pane_ids(&tabs, b), [pane]);
    assert_eq!(tabs.by_session(SessionId(4)), None, "not started yet");
    tabs.focused_pane_mut().unwrap().session = Some(SessionId(4));
    assert_eq!(tabs.by_session(SessionId(4)), Some((b, pane)));
    assert!(tabs.pane_mut(b, pane).is_some());
    assert!(tabs.pane_mut(b, PaneId(999)).is_none());
}

#[test]
fn close_returns_every_leaf_session() {
    let (mut tabs, [a, b, _]) = three();
    let _ = add_pane(&mut tabs, a);
    let _ = add_pane(&mut tabs, a);
    let panes = pane_ids(&tabs, a);
    assert_eq!(panes.len(), 3);
    for (i, &pane) in panes.iter().enumerate() {
        tabs.pane_mut(a, pane).unwrap().session = Some(SessionId(10 + i as u64));
    }
    tabs.by_id(b).unwrap().focused_pane_mut().unwrap().session = Some(SessionId(20));
    let mut closed = tabs.close(a);
    closed.sort_unstable();
    assert_eq!(closed, [SessionId(10), SessionId(11), SessionId(12)]);
    assert_eq!(tabs.panes_mut().count(), 2, "the other tabs' panes remain");
    assert_eq!(tabs.by_session(SessionId(20)).map(|(t, _)| t), Some(b));
}

#[test]
fn the_tab_shows_its_focused_pane() {
    let (mut tabs, [a, b, _]) = three();
    let first = pane(&tabs, a);
    let second = add_pane(&mut tabs, a);
    tabs.pane_mut(a, first).unwrap().title = "left".into();
    tabs.pane_mut(a, second).unwrap().title = "right".into();
    tabs.pane_mut(a, second).unwrap().bell = true;
    assert_eq!(tabs.get(a).unwrap().title(), "left");
    assert!(!tabs.get(a).unwrap().bell());
    assert!(tabs.focus(0, second));
    assert_eq!(tabs.get(a).unwrap().title(), "right");
    assert!(tabs.get(a).unwrap().bell());
    // A pane of another tab, or no tab at all, changes nothing.
    assert!(!tabs.focus(0, pane(&tabs, b)));
    assert!(!tabs.focus(7, second));
    assert_eq!(tabs.get(a).unwrap().focused_pane_id(), Some(second));
}

#[test]
fn a_separator_drag_stops_at_the_padded_minimum() {
    let space = area(800, 600);
    let (tabs, a, left, right) = side_by_side(space);
    let term = tabs.get(a).unwrap().terminal().unwrap();
    let sep = term.tree.layout(space, SEPARATOR_PX).separators[0];
    let rect = |t: &PaneTree, id: PaneId| {
        t.layout(space, SEPARATOR_PX)
            .panes
            .iter()
            .find(|(p, _)| *p == id)
            .unwrap()
            .1
    };
    let cols = |leaf: RectPx| leaf_grid(leaf, cell(), 96).unwrap().cols;
    // A small move follows the pointer.
    let tree = dragged_tree(term, &sep, sep.rect.x + 16, space, cell(), 96).unwrap();
    assert!((rect(&tree, left).w - (sep.rect.x + 16)).abs() <= 1);
    // Far to the right: the right pane keeps 20 columns inside its padding (180 px), not
    // the 160 px of 20 bare cells the tree alone allows.
    let tree = dragged_tree(term, &sep, 790, space, cell(), 96).unwrap();
    assert_eq!(cols(rect(&tree, right)), MIN_COLS);
    assert!(rect(&tree, right).w <= 181, "{:?}", rect(&tree, right));
    // Far to the left, the left pane.
    let tree = dragged_tree(term, &sep, 5, space, cell(), 96).unwrap();
    assert_eq!(cols(rect(&tree, left)), MIN_COLS);
    // Where it already is, or with a split that is gone, nothing moves.
    assert!(dragged_tree(term, &sep, sep.rect.x, space, cell(), 96).is_none());
    let stale = dolf_ui::Separator {
        between: (right, left),
        ..sep
    };
    assert!(dragged_tree(term, &stale, 400, space, cell(), 96).is_none());
}

#[test]
fn a_composing_pane_that_moves_needs_its_ime_window_moved() {
    let space = area(800, 600);
    let (mut tabs, a, _, right) = side_by_side(space);
    // Not composing: nothing to move, wherever the pane is.
    assert_eq!(tabs.composing_origin(), None);
    tabs.pane_mut(a, right).unwrap().composition = Some(Composition {
        text: "x".into(),
        cursor: 1,
    });
    let before = tabs.composing_origin();
    assert!(before.is_some());
    // A relayout that leaves the pane where it is moves no IME window.
    tabs.by_id(a)
        .unwrap()
        .terminal_mut()
        .unwrap()
        .place(space, 96);
    assert!(!ime_moved(before, tabs.composing_origin()));
    // The separator on its left is dragged: the pane's corner moves, its cell does not.
    let term = tabs.by_id(a).unwrap().terminal_mut().unwrap();
    let sep = term.tree.layout(space, SEPARATOR_PX).separators[0];
    term.tree = dragged_tree(term, &sep, sep.rect.x - 40, space, cell(), 96).unwrap();
    term.place(space, 96);
    assert!(ime_moved(before, tabs.composing_origin()));
    // The composition ended: nothing to move.
    tabs.pane_mut(a, right).unwrap().composition = None;
    assert!(!ime_moved(before, tabs.composing_origin()));
}

#[test]
fn a_pane_switch_resets_the_old_pane_and_activates_the_new_one() {
    use crate::app::input::switch_report;
    use dolf_term::{MouseModes, MouseTracking, Side};
    use dolf_ui::{CellHit, PointerAction, PointerContext};
    use dolf_window::{KeyMods, MouseButton};
    let (mut tabs, a, left, right) = side_by_side(area(800, 600));
    let now = Instant::now();
    // The left pane rang the bell in the background, and the right one's application saw a
    // button go down.
    tabs.pane_mut(a, left).unwrap().bell = true;
    let reporting = PointerContext {
        modes: MouseModes {
            tracking: MouseTracking::Click,
            ..MouseModes::default()
        },
        has_selection: false,
        rows: 24,
    };
    let at = CellHit {
        row: 1,
        col: 1,
        side: Side::Left,
    };
    let pressed = tabs.pane_mut(a, right).unwrap().pointer.on_down(
        MouseButton::Left,
        at,
        KeyMods::default(),
        1,
        &reporting,
    );
    assert!(matches!(pressed.as_slice(), [PointerAction::Report(_)]));
    // Leaving the right pane releases that button to its application.
    let releases = leave_state(tabs.pane_mut(a, right).unwrap(), now);
    assert!(
        matches!(releases.as_slice(), [PointerAction::Report(_)]),
        "{releases:?}"
    );
    assert!(tabs.focus(0, left));
    enter_state(tabs.pane_mut(a, left).unwrap(), now);
    assert!(!tabs.pane_mut(a, left).unwrap().bell, "the bell is seen");
    // Mode 1004: a focus-out to the old pane and a focus-in to the new one, only while the
    // window has the focus and the application asked for them.
    let on = MouseModes {
        focus_events: true,
        ..MouseModes::default()
    };
    assert_eq!(switch_report(true, false, on), Some(&b"\x1b[O"[..]));
    assert_eq!(switch_report(true, true, on), Some(&b"\x1b[I"[..]));
    assert_eq!(switch_report(false, true, on), None);
    assert_eq!(switch_report(true, true, MouseModes::default()), None);
}
