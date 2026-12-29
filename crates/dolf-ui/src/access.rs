//! The interface as an assistive technology sees it: a flat list of elements with what each one
//! is, what it says, where it is and what can be done with it (ARCHITECTURE.md §4.20).
//!
//! It is built from the layouts and models the view is drawn and hit-tested with, and says the
//! same texts. Each area describes itself (`chrome::access`, `search_bar::access` and the
//! `access` of every view); this module holds the list and the panes. What an element does is
//! the target of a click on it ([`AccessTarget`]), so a request of a client runs what the click
//! runs.
//!
//! The text of a terminal comes from the terminal itself: here it is only handed on with its pane.
//! Names, values and texts are never logged (D24, S27).

#[cfg(test)]
pub(crate) mod tests;

use std::sync::Arc;

use dolf_render::RectF;
use dolf_window::{
    AccessFocus, AccessId, AccessNode, AccessRect, AccessRole, AccessText, AccessValue,
};

use crate::text_field::FieldView;
use crate::views::usage::UsageHit;
use crate::{ChromeHit, HeaderButton, NewSessionHit, PaneId, SearchHit};

/// What an element stands for: what a click on it hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessTarget {
    Chrome(ChromeHit),
    Search(SearchHit),
    NewSession(NewSessionHit),
    Usage(UsageHit),
    /// A terminal pane of the active tab.
    Pane(PaneId),
    /// A button of the header of that pane.
    Header(PaneId, HeaderButton),
    /// The view of the active tab, where nothing else answers.
    View,
}

/// The elements of a frame.
#[derive(Debug, Default)]
pub struct AccessTree {
    nodes: Vec<AccessNode>,
    /// The target of each node, in the same order.
    targets: Vec<Option<AccessTarget>>,
    /// The client area: nothing is described out of it.
    client: RectF,
}

impl AccessTree {
    /// An empty list for a client area of `client` DIPs, at the origin.
    #[must_use]
    pub fn new(client: RectF) -> AccessTree {
        AccessTree {
            client,
            ..AccessTree::default()
        }
    }

    #[must_use]
    pub fn nodes(&self) -> &[AccessNode] {
        &self.nodes
    }

    #[must_use]
    pub fn into_nodes(self) -> Vec<AccessNode> {
        self.nodes
    }

    /// The element `id` and what it stands for, if it is in the list.
    #[must_use]
    pub fn get(&self, id: AccessId) -> Option<(&AccessNode, Option<AccessTarget>)> {
        let i = self.nodes.iter().position(|n| n.id == id)?;
        Some((&self.nodes[i], self.targets[i]))
    }

    /// Adds `item` inside `parent` (`None`: the window), cut to it: what sticks out is not on
    /// the screen.
    pub(crate) fn add(&mut self, parent: Option<AccessId>, item: Item) -> AccessId {
        let within = parent
            .and_then(|id| self.get(id))
            .map_or(self.client, |(n, _)| from_access(n.rect));
        let mut node = item.node;
        node.parent = parent;
        node.rect = to_access(cut(item.rect, within));
        let id = node.id;
        debug_assert!(self.get(id).is_none(), "{} is there twice", node.tag);
        self.nodes.push(node);
        self.targets.push(item.target);
        id
    }

    /// Adds the panes of a terminal tab.
    pub fn add_panes<'a>(&mut self, panes: impl Iterator<Item = (PaneAccess<'a>, AccessText)>) {
        for (pane, text) in panes {
            let name = if pane.folder.is_empty() {
                pane.title.to_owned()
            } else {
                format!("{}, {}", pane.title, pane.folder)
            };
            let item = Item::new(AccessRole::Terminal, "terminal", &name, pane.rect)
                .key(pane.id.0)
                .on(AccessTarget::Pane(pane.id))
                .focusable(pane.focused)
                .reads(text);
            self.add(None, item);
        }
    }
}

/// A terminal pane to describe.
#[derive(Clone, Copy)]
pub struct PaneAccess<'a> {
    pub id: PaneId,
    /// Its title or, without one, the name of its shell.
    pub title: &'a str,
    /// The folder it is in; empty if it is not known.
    pub folder: &'a str,
    pub rect: RectF,
    /// It gets the keys, and the window has the focus.
    pub focused: bool,
}

/// Never the title nor the folder (S17).
impl std::fmt::Debug for PaneAccess<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PaneAccess")
            .field("id", &self.id)
            .field("rect", &self.rect)
            .field("focused", &self.focused)
            .finish_non_exhaustive()
    }
}

/// An element to add, under construction.
pub(crate) struct Item {
    node: AccessNode,
    rect: RectF,
    target: Option<AccessTarget>,
}

impl Item {
    /// An enabled element that does nothing. `tag` names it for tests and tools, and tells it
    /// from the others; see [`Item::key`] for the ones that repeat.
    pub(crate) fn new(role: AccessRole, tag: &'static str, name: &str, rect: RectF) -> Item {
        Item {
            node: AccessNode::new(id_of(tag, 0), role, tag, name),
            rect,
            target: None,
        }
    }

    /// Tells it from the other elements with its tag. The key goes with the thing itself (a tab,
    /// a pane), not with its place, so the element is the same one when it moves.
    pub(crate) fn key(mut self, key: u64) -> Item {
        self.node.id = id_of(self.node.tag, key);
        self
    }

    /// What a click on it hits.
    pub(crate) fn on(mut self, target: AccessTarget) -> Item {
        self.target = Some(target);
        self
    }

    /// It can be pressed: a click on `target`.
    pub(crate) fn press(mut self, target: AccessTarget) -> Item {
        self.node.press = true;
        self.on(target)
    }

    /// Its shortcut, or why it does nothing.
    pub(crate) fn help(mut self, help: Option<&'static str>) -> Item {
        self.node.help = help.unwrap_or("");
        self
    }

    pub(crate) fn enabled(mut self, enabled: bool) -> Item {
        self.node.enabled = enabled;
        self
    }

    /// One of several choices, and whether it is the chosen one.
    pub(crate) fn choice(mut self, selected: bool) -> Item {
        self.node.selected = Some(selected);
        self
    }

    /// It shows `value` and opens a menu.
    pub(crate) fn selector(mut self, value: &str, open: bool) -> Item {
        self.node.expanded = Some(open);
        self.node.value = Some(AccessValue {
            text: value.to_owned(),
            editable: false,
        });
        self
    }

    /// It shows `text`, to be read by lines, words or characters.
    fn reads(mut self, text: AccessText) -> Item {
        self.node.text = Some(Arc::new(text));
        self
    }

    /// It can have the keyboard focus, and whether it does.
    pub(crate) fn focusable(mut self, focused: bool) -> Item {
        self.node.focus = if focused {
            AccessFocus::Has
        } else {
            AccessFocus::Can
        };
        self
    }

    /// It is the text field of `view`.
    pub(crate) fn field(mut self, view: &FieldView<'_>) -> Item {
        self.node.value = Some(AccessValue {
            text: view.field.text().to_owned(),
            editable: true,
        });
        self.focusable(view.focused)
    }
}

/// The id of the element `tag` with this key: FNV-1a, so that nothing has to be numbered.
fn id_of(tag: &str, key: u64) -> AccessId {
    AccessId(hash(tag.bytes().chain(key.to_le_bytes())))
}

pub(crate) fn hash(bytes: impl Iterator<Item = u8>) -> u64 {
    bytes.fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// What of `r` is inside `within`; empty if nothing is.
fn cut(r: RectF, within: RectF) -> RectF {
    let (left, top) = (r.x.max(within.x), r.y.max(within.y));
    let right = (r.x + r.w).min(within.x + within.w);
    let bottom = (r.y + r.h).min(within.y + within.h);
    if right > left && bottom > top {
        RectF {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        }
    } else {
        RectF::default()
    }
}

fn to_access(r: RectF) -> AccessRect {
    AccessRect {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
    }
}

fn from_access(r: AccessRect) -> RectF {
    RectF {
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
    }
}
