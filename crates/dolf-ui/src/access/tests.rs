use dolf_window::AccessLine;

use super::*;

/// What every tree must be: parents before their children and around them, no id twice, and a
/// name for everything.
pub(crate) fn check(tree: &AccessTree) {
    let nodes = tree.nodes();
    for (i, n) in nodes.iter().enumerate() {
        assert!(!n.name.trim().is_empty(), "{} has no name", n.tag);
        assert!(nodes[..i].iter().all(|m| m.id != n.id), "{} twice", n.tag);
        let around = match n.parent {
            Some(id) => {
                let parent = nodes[..i].iter().find(|m| m.id == id);
                parent
                    .unwrap_or_else(|| panic!("{} before its parent", n.tag))
                    .rect
            }
            None => to_access(tree.client),
        };
        let r = n.rect;
        assert!([r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()));
        assert!(
            r.is_empty()
                || (r.x >= around.x - 0.01
                    && r.y >= around.y - 0.01
                    && r.x + r.w <= around.x + around.w + 0.01
                    && r.y + r.h <= around.y + around.h + 0.01),
            "{} at {r:?} is out of {around:?}",
            n.tag
        );
        let (_, target) = tree.get(n.id).unwrap();
        let acts = n.press
            || n.selected.is_some()
            || n.expanded.is_some()
            || n.focus != AccessFocus::Never;
        assert!(!acts || target.is_some(), "{} does nothing", n.tag);
    }
    let focused = nodes.iter().filter(|n| n.focus == AccessFocus::Has).count();
    assert!(focused <= 1, "{focused} elements have the focus");
}

/// The nodes with `tag`, in order.
pub(crate) fn tagged<'a>(tree: &'a AccessTree, tag: &str) -> Vec<&'a AccessNode> {
    tree.nodes().iter().filter(|n| n.tag == tag).collect()
}

/// The only node with `tag`.
pub(crate) fn only<'a>(tree: &'a AccessTree, tag: &str) -> &'a AccessNode {
    match tagged(tree, tag)[..] {
        [node] => node,
        ref all => panic!("{} nodes are {tag}", all.len()),
    }
}

pub(crate) fn target(tree: &AccessTree, node: &AccessNode) -> Option<AccessTarget> {
    tree.get(node.id).and_then(|(_, target)| target)
}

const CLIENT: RectF = RectF {
    x: 0.0,
    y: 0.0,
    w: 800.0,
    h: 600.0,
};

/// A pane that shows a line.
fn text() -> AccessText {
    let line = AccessLine {
        number: 3,
        text: "vim".to_owned(),
        starts: vec![(0, 0), (1, 1), (2, 2)],
        end: 3,
        wraps: false,
    };
    AccessText {
        lines: vec![line],
        cursor: None,
        selection: Vec::new(),
        origin: (4.0, 48.0),
        cell: (8.0, 16.0),
        columns: 80,
        typed: 0,
        keys: 0,
        alternate: false,
        live: true,
    }
}

#[test]
fn a_pane_says_its_title_and_folder_and_has_the_focus() {
    let pane = |id, title, folder, x, focused| PaneAccess {
        id: PaneId(id),
        title,
        folder,
        rect: RectF {
            x,
            y: 44.0,
            w: 400.0,
            h: 556.0,
        },
        focused,
    };
    let mut tree = AccessTree::new(CLIENT);
    let panes = [
        pane(7, "vim", r"C:\dev", 0.0, false),
        pane(8, "pwsh", "", 400.0, true),
    ];
    tree.add_panes(panes.into_iter().map(|pane| (pane, text())));
    check(&tree);
    let shown: Vec<_> = tagged(&tree, "terminal")
        .iter()
        .map(|n| (n.name.as_str(), n.focus, target(&tree, n)))
        .collect();
    let on = |id| Some(AccessTarget::Pane(PaneId(id)));
    assert_eq!(
        shown,
        [
            (r"vim, C:\dev", AccessFocus::Can, on(7)),
            ("pwsh", AccessFocus::Has, on(8)),
        ]
    );
    assert!(tree.nodes().iter().all(|n| n.role == AccessRole::Terminal));
    assert!(
        tree.nodes()
            .iter()
            .all(|n| n.text.as_deref() == Some(&text()))
    );
    let shown = format!("{panes:?} {tree:?}");
    assert!(!shown.contains("vim") && !shown.contains("dev"), "{shown}");
}

#[test]
fn an_element_is_cut_to_the_one_that_holds_it() {
    let at = |x, y, w, h| RectF { x, y, w, h };
    let mut tree = AccessTree::new(CLIENT);
    let group = |tag, r| Item::new(AccessRole::Group, tag, tag, r);
    let outer = tree.add(None, group("outer", at(700.0, 0.0, 200.0, 100.0)));
    tree.add(Some(outer), group("inner", at(600.0, 50.0, 150.0, 100.0)));
    tree.add(Some(outer), group("out", at(0.0, 0.0, 700.0, 100.0)));
    check(&tree);
    let rect = |tag| from_access(only(&tree, tag).rect);
    assert_eq!(rect("outer"), at(700.0, 0.0, 100.0, 100.0));
    assert_eq!(rect("inner"), at(700.0, 50.0, 50.0, 50.0));
    assert_eq!(
        rect("out"),
        RectF::default(),
        "touching is not being inside"
    );
}

#[test]
fn ids_go_with_the_key_and_the_tag() {
    assert_eq!(id_of("tab", 1), id_of("tab", 1));
    assert_ne!(id_of("tab", 1), id_of("tab", 2));
    assert_ne!(id_of("tab", 1), id_of("tab-close", 1));
}
