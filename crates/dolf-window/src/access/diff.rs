//! What changed from one published tree to the next, for the clients that listen.

use std::collections::HashMap;

use super::tree::{AccessId, AccessNode, Tree};

/// A change a client is told about.
#[derive(Clone, PartialEq, Eq)]
pub(super) enum Change {
    /// The children of this node (`None`: of the window) are others, or in another order.
    Children(Option<AccessId>),
    Name {
        id: AccessId,
        old: String,
        new: String,
    },
    Value {
        id: AccessId,
        old: String,
        new: String,
    },
    Enabled {
        id: AccessId,
        now: bool,
    },
    Expanded {
        id: AccessId,
        now: bool,
    },
    /// This choice is the selected one now.
    Selected(AccessId),
    /// This pane shows another text.
    Text(AccessId),
    /// The cursor of this pane is in another place, or its selection is another.
    Cursor(AccessId),
    /// This node has the keyboard focus now.
    Focus(AccessId),
}

/// Never the texts (D24, S27).
impl std::fmt::Debug for Change {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Children(id) => f.debug_tuple("Children").field(id).finish(),
            Self::Name { id, .. } => f.debug_tuple("Name").field(id).finish(),
            Self::Value { id, .. } => f.debug_tuple("Value").field(id).finish(),
            Self::Enabled { id, now } => f.debug_tuple("Enabled").field(id).field(now).finish(),
            Self::Expanded { id, now } => f.debug_tuple("Expanded").field(id).field(now).finish(),
            Self::Selected(id) => f.debug_tuple("Selected").field(id).finish(),
            Self::Text(id) => f.debug_tuple("Text").field(id).finish(),
            Self::Cursor(id) => f.debug_tuple("Cursor").field(id).finish(),
            Self::Focus(id) => f.debug_tuple("Focus").field(id).finish(),
        }
    }
}

/// What to tell of the step from `old` to `new`: first the structure, so that a client knows the
/// nodes the rest is about, and the focus last. A node that is new says nothing else, but for the
/// one that is now the choice of a list that was there: a tab that opens in view.
pub(super) fn changes(old: &Tree, new: &Tree) -> Vec<Change> {
    let before: HashMap<AccessId, &AccessNode> = old.nodes().iter().map(|n| (n.id, n)).collect();
    let children = |tree: &Tree| {
        let mut of: HashMap<Option<AccessId>, Vec<AccessId>> = HashMap::new();
        for n in tree.nodes() {
            of.entry(n.parent).or_default().push(n.id);
        }
        of
    };
    let (was, is) = (children(old), children(new));
    let survivors = new.nodes().iter().filter(|n| before.contains_key(&n.id));
    let mut out: Vec<Change> = std::iter::once(None)
        .chain(survivors.map(|n| Some(n.id)))
        .filter(|parent| was.get(parent) != is.get(parent))
        .map(Change::Children)
        .collect();
    for n in new.nodes() {
        if let Some(b) = before.get(&n.id) {
            of_node(b, n, &mut out);
        } else if n.selected == Some(true)
            && let Some(list) = new.container(n)
            && before.contains_key(&list.id)
        {
            out.push(Change::Selected(n.id));
        }
    }
    let focus = new.focused().map(|n| n.id);
    if focus != old.focused().map(|n| n.id) {
        out.extend(focus.map(Change::Focus));
    }
    out
}

/// What changed of a node that was there already.
fn of_node(old: &AccessNode, new: &AccessNode, out: &mut Vec<Change>) {
    let id = new.id;
    if old.name != new.name {
        out.push(Change::Name {
            id,
            old: old.name.clone(),
            new: new.name.clone(),
        });
    }
    if let (Some(a), Some(b)) = (&old.value, &new.value)
        && a.text != b.text
    {
        out.push(Change::Value {
            id,
            old: a.text.clone(),
            new: b.text.clone(),
        });
    }
    if old.enabled != new.enabled {
        out.push(Change::Enabled {
            id,
            now: new.enabled,
        });
    }
    if let Some(now) = new.expanded.filter(|_| old.expanded != new.expanded) {
        out.push(Change::Expanded { id, now });
    }
    if new.selected == Some(true) && old.selected != new.selected {
        out.push(Change::Selected(id));
    }
    if let (Some(a), Some(b)) = (&old.text, &new.text) {
        if a.lines != b.lines {
            out.push(Change::Text(id));
        }
        if (a.cursor, &a.selection) != (b.cursor, &b.selection) {
            out.push(Change::Cursor(id));
        }
    }
}

#[cfg(test)]
mod tests;
