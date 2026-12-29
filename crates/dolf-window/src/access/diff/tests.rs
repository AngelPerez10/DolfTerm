use std::sync::Arc;

use super::super::text::tests::text;
use super::super::text::{AccessSpot, AccessText};
use super::super::tree::{AccessFocus, AccessRole, AccessValue};
use super::*;

fn node(id: u64, parent: Option<u64>) -> AccessNode {
    AccessNode {
        parent: parent.map(AccessId),
        ..AccessNode::new(AccessId(id), AccessRole::Button, "node", "a")
    }
}

fn step(old: &[AccessNode], new: &[AccessNode]) -> Vec<Change> {
    changes(&Tree::new(old.to_vec()), &Tree::new(new.to_vec()))
}

#[test]
fn the_same_list_changes_nothing() {
    let list = [node(1, None), node(2, Some(1))];
    assert_eq!(step(&list, &list), []);
}

#[test]
fn only_the_parent_whose_children_changed_is_told() {
    let old = [node(1, None), node(2, Some(1)), node(3, None)];
    // A new node, with a child of its own: one change, of the parent that was there.
    let new = [
        node(1, None),
        node(2, Some(1)),
        node(4, Some(1)),
        node(5, Some(4)),
        node(3, None),
    ];
    assert_eq!(step(&old, &new), [Change::Children(Some(AccessId(1)))]);
    // Gone again.
    assert_eq!(step(&new, &old), [Change::Children(Some(AccessId(1)))]);
    // Another order of the same children.
    let swapped = [node(3, None), node(1, None), node(2, Some(1))];
    assert_eq!(step(&old, &swapped), [Change::Children(None)]);
}

#[test]
fn a_node_tells_each_thing_that_changed_and_the_focus_goes_last() {
    let old = AccessNode {
        value: Some(AccessValue {
            text: "x".into(),
            editable: true,
        }),
        selected: Some(false),
        expanded: Some(true),
        ..node(1, None)
    };
    let new = AccessNode {
        name: "b".into(),
        value: Some(AccessValue {
            text: "y".into(),
            editable: true,
        }),
        enabled: false,
        selected: Some(true),
        expanded: Some(false),
        focus: AccessFocus::Has,
        ..old.clone()
    };
    let id = AccessId(1);
    let text = |a: &str, b: &str| (a.to_owned(), b.to_owned());
    let ((a, b), (x, y)) = (text("a", "b"), text("x", "y"));
    assert_eq!(
        step(std::slice::from_ref(&old), std::slice::from_ref(&new)),
        [
            Change::Name { id, old: a, new: b },
            Change::Value { id, old: x, new: y },
            Change::Enabled { id, now: false },
            Change::Expanded { id, now: false },
            Change::Selected(id),
            Change::Focus(id),
        ]
    );
    // What is no longer selected or focused says nothing: its successor does.
    let left = AccessNode {
        selected: Some(false),
        focus: AccessFocus::Can,
        ..new.clone()
    };
    assert_eq!(step(&[new], &[left]), []);
}

#[test]
fn a_new_choice_that_is_the_selected_one_is_told_if_its_list_was_there() {
    let list = |id| AccessNode {
        role: AccessRole::TabList,
        ..node(id, None)
    };
    let choice = |id, of, selected| AccessNode {
        selected: Some(selected),
        ..node(id, Some(of))
    };
    let old = [list(1), choice(2, 1, true)];
    let (parent, new) = (Some(AccessId(1)), AccessId(3));
    // A tab that opens is the one in view.
    let opened = [list(1), choice(2, 1, false), choice(3, 1, true)];
    assert_eq!(
        step(&old, &opened),
        [Change::Children(parent), Change::Selected(new)]
    );
    // One that opens behind says nothing.
    let behind = [list(1), choice(2, 1, true), choice(3, 1, false)];
    assert_eq!(step(&old, &behind), [Change::Children(parent)]);
    // Nor does the choice of a list that is new too: whoever reads the list finds it.
    let with_list = [list(1), choice(2, 1, true), list(4), choice(5, 4, true)];
    assert_eq!(step(&old, &with_list), [Change::Children(None)]);
}

#[test]
fn a_text_tells_its_lines_and_its_cursor_apart() {
    let shown = |rows: &[&str], cursor| AccessNode {
        text: Some(Arc::new(AccessText {
            cursor,
            ..text(0, rows)
        })),
        ..node(1, None)
    };
    let at = |col| Some(AccessSpot { line: 0, col });
    let id = AccessId(1);
    let old = [shown(&["one"], at(0))];
    assert_eq!(step(&old, &old), []);
    assert_eq!(step(&old, &[shown(&["one"], at(1))]), [Change::Cursor(id)]);
    let more = [shown(&["one", "two"], at(0))];
    assert_eq!(step(&old, &more), [Change::Text(id)]);
    // What else a text carries is not for the clients.
    let mut typed = shown(&["one"], at(0));
    typed.text = typed.text.map(|t| {
        Arc::new(AccessText {
            typed: 9,
            keys: 9,
            ..(*t).clone()
        })
    });
    assert_eq!(step(&old, &[typed]), []);
}

#[test]
fn a_moved_or_resized_node_is_no_news() {
    let old = node(1, None);
    let mut new = old.clone();
    new.rect.w = 10.0;
    assert_eq!(step(&[old], &[new]), []);
}

#[test]
fn debug_never_shows_the_texts() {
    let change = Change::Name {
        id: AccessId(1),
        old: "secret".into(),
        new: "secret".into(),
    };
    assert!(!format!("{change:?}").contains("secret"));
}
