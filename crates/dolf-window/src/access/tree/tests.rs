use super::*;

fn node(id: u64, parent: Option<u64>, role: AccessRole) -> AccessNode {
    AccessNode {
        parent: parent.map(AccessId),
        ..AccessNode::new(AccessId(id), role, "node", "secret name")
    }
}

fn sample() -> Tree {
    let tab = |id, on| AccessNode {
        selected: Some(on),
        ..node(id, Some(1), AccessRole::Tab)
    };
    Tree::new(vec![
        node(1, None, AccessRole::TabList),
        tab(2, false),
        node(3, Some(2), AccessRole::Button),
        tab(4, true),
        node(5, Some(1), AccessRole::Button),
        node(6, None, AccessRole::Terminal),
    ])
}

fn ids<'a>(nodes: impl Iterator<Item = &'a AccessNode>) -> Vec<u64> {
    nodes.map(|n| n.id.0).collect()
}

#[test]
fn children_and_siblings_follow_the_order_of_the_list() {
    let tree = sample();
    assert_eq!(ids(tree.children(None)), [1, 6]);
    assert_eq!(ids(tree.children(Some(AccessId(1)))), [2, 4, 5]);
    assert_eq!(ids(tree.children(Some(AccessId(6)))), []);
    let sibling = |id, after| {
        let of = tree.get(AccessId(id)).unwrap();
        tree.sibling(of, after).map(|n| n.id.0)
    };
    assert_eq!((sibling(2, false), sibling(2, true)), (None, Some(4)));
    assert_eq!((sibling(4, false), sibling(4, true)), (Some(2), Some(5)));
    assert_eq!((sibling(5, false), sibling(5, true)), (Some(4), None));
    assert_eq!((sibling(1, true), sibling(6, false)), (Some(6), Some(1)));
    assert_eq!((sibling(3, false), sibling(3, true)), (None, None));
}

/// The one after a repeated one would be itself, and a client that goes through them, and UI
/// Automation with it, would not end.
#[test]
fn a_repeated_id_is_there_once() {
    let group = |id| node(id, None, AccessRole::Group);
    let inside = node(3, Some(1), AccessRole::Button);
    let tree = Tree::new(vec![group(1), group(1), inside, group(2)]);
    assert_eq!(ids(tree.nodes().iter()), [1, 3, 2]);
    let mut seen = Vec::new();
    let mut at = tree.children(None).next();
    while let Some(node) = at {
        assert!(seen.len() < 3, "it does not end: {seen:?}");
        seen.push(node.id.0);
        at = tree.sibling(node, true);
    }
    assert_eq!(seen, [1, 2]);
}

#[test]
fn a_choice_counts_only_its_own_kind() {
    let tree = sample();
    let position = |id| tree.position(tree.get(AccessId(id)).unwrap());
    assert_eq!(position(2), Some((1, 2)));
    assert_eq!(position(4), Some((2, 2)));
    assert_eq!(position(5), None, "a button is not a choice");
}

#[test]
fn a_choice_belongs_to_the_nearest_list_above_it() {
    let item = |id, parent, on| AccessNode {
        selected: Some(on),
        ..node(id, Some(parent), AccessRole::ListItem)
    };
    let tree = Tree::new(vec![
        node(1, None, AccessRole::List),
        node(2, Some(1), AccessRole::Group),
        item(3, 2, true),
        node(4, None, AccessRole::Group),
        item(5, 4, true),
    ]);
    let container = |id| tree.container(tree.get(AccessId(id)).unwrap());
    assert_eq!(container(3).map(|n| n.id.0), Some(1));
    assert_eq!(container(5), None, "a group holds no selection");
    assert_eq!(container(2), None, "not a choice");
    assert_eq!(ids(tree.choices(AccessId(1))), [3]);
    assert_eq!(ids(tree.choices(AccessId(2))), []);
}

#[test]
fn the_innermost_or_topmost_node_is_the_one_under_the_pointer() {
    let place = |id, parent, [x, y, w, h]: [f32; 4]| AccessNode {
        rect: AccessRect { x, y, w, h },
        ..node(id, parent, AccessRole::Group)
    };
    let tree = Tree::new(vec![
        place(1, None, [0.0, 0.0, 100.0, 100.0]),
        place(2, Some(1), [10.0, 10.0, 20.0, 20.0]),
        place(3, None, [20.0, 20.0, 40.0, 40.0]),
        place(4, None, [0.0, 0.0, 0.0, 0.0]),
    ]);
    let at = |x, y| tree.at((x, y)).map(|n| n.id.0);
    assert_eq!(at(5.0, 5.0), Some(1));
    assert_eq!(at(15.0, 15.0), Some(2));
    assert_eq!(at(25.0, 25.0), Some(3), "drawn over the others");
    assert_eq!(at(100.0, 100.0), None, "the right and bottom edges are out");
}

#[test]
fn debug_never_shows_names_nor_values() {
    let mut n = node(1, None, AccessRole::Edit);
    n.value = Some(AccessValue {
        text: "secret value".into(),
        editable: true,
    });
    let request = AccessRequest {
        id: n.id,
        action: AccessAction::SetValue("secret text".into()),
    };
    let shown = format!("{n:?} {request:?}");
    assert!(!shown.contains("secret"), "{shown}");
    assert!(shown.contains("name_len: 11") && shown.contains("len: 12"));
}
