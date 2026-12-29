//! What the app publishes: a flat list of nodes, and what a client may ask of one.

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use super::text::AccessText;

/// The identity of a node, chosen by the app: the same element keeps it from one list to the
/// next, and it is never given to another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AccessId(pub u64);

/// What a node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessRole {
    /// A part of the window that holds others.
    Group,
    Button,
    /// The row of tabs, and one tab of it.
    TabList,
    Tab,
    List,
    ListItem,
    /// One of a few choices that are all shown.
    Radio,
    /// A text field.
    Edit,
    /// A choice that opens a menu.
    ComboBox,
    Text,
    /// A terminal pane.
    Terminal,
}

/// A rectangle in DIPs, from the top-left corner of the client area. Empty for what is not on the
/// screen (a tab that does not fit, a figure scrolled out of the view).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AccessRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl AccessRect {
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }

    /// What of it is inside `within`; empty if nothing is.
    pub(super) fn cut(self, within: AccessRect) -> AccessRect {
        let (x, y) = (self.x.max(within.x), self.y.max(within.y));
        AccessRect {
            x,
            y,
            w: (self.x + self.w).min(within.x + within.w) - x,
            h: (self.y + self.h).min(within.y + within.h) - y,
        }
    }

    pub(super) fn contains(self, (x, y): (f32, f32)) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}

/// Whether a node can have the keyboard focus, and whether it has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccessFocus {
    #[default]
    Never,
    Can,
    Has,
}

/// The text a node holds, besides its name.
#[derive(Clone, PartialEq, Eq)]
pub struct AccessValue {
    pub text: String,
    /// The user can write it.
    pub editable: bool,
}

/// Only the length (S27).
impl fmt::Debug for AccessValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessValue")
            .field("len", &self.text.len())
            .field("editable", &self.editable)
            .finish()
    }
}

/// An element of the interface.
#[derive(Clone, PartialEq)]
pub struct AccessNode {
    pub id: AccessId,
    /// The node that holds it, which comes before it in the list; `None` for the window.
    pub parent: Option<AccessId>,
    pub role: AccessRole,
    /// A fixed name for tests and tools (`AutomationId`), the same in every language.
    pub tag: &'static str,
    /// What a screen reader says.
    pub name: String,
    /// Its shortcut, or why it does nothing yet; empty if there is nothing to add.
    pub help: &'static str,
    pub rect: AccessRect,
    pub enabled: bool,
    /// A client can press it (besides selecting or expanding it).
    pub press: bool,
    pub focus: AccessFocus,
    /// `None` for what is not one of several choices.
    pub selected: Option<bool>,
    /// `None` for what opens nothing.
    pub expanded: Option<bool>,
    pub value: Option<AccessValue>,
    /// What a terminal pane shows, to be read by lines, words or characters.
    pub text: Option<Arc<AccessText>>,
}

impl AccessNode {
    /// An enabled node that does nothing.
    #[must_use]
    pub fn new(id: AccessId, role: AccessRole, tag: &'static str, name: &str) -> AccessNode {
        AccessNode {
            id,
            parent: None,
            role,
            tag,
            name: name.to_owned(),
            help: "",
            rect: AccessRect::default(),
            enabled: true,
            press: false,
            focus: AccessFocus::Never,
            selected: None,
            expanded: None,
            value: None,
            text: None,
        }
    }
}

/// Never the name nor the value (D24, S27).
impl fmt::Debug for AccessNode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessNode")
            .field("id", &self.id)
            .field("parent", &self.parent)
            .field("role", &self.role)
            .field("tag", &self.tag)
            .field("name_len", &self.name.len())
            .field("rect", &self.rect)
            .field("enabled", &self.enabled)
            .field("focus", &self.focus)
            .field("selected", &self.selected)
            .field("expanded", &self.expanded)
            .field("value", &self.value)
            .field("text", &self.text)
            .finish_non_exhaustive()
    }
}

/// What a client asks of a node.
#[derive(Clone, PartialEq, Eq)]
pub enum AccessAction {
    Press,
    Select,
    Expand,
    Collapse,
    Focus,
    /// Put this text in the field, in place of the one it holds.
    SetValue(String),
}

/// Only the length of the text (S27).
impl fmt::Debug for AccessAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Press => f.write_str("Press"),
            Self::Select => f.write_str("Select"),
            Self::Expand => f.write_str("Expand"),
            Self::Collapse => f.write_str("Collapse"),
            Self::Focus => f.write_str("Focus"),
            Self::SetValue(text) => f
                .debug_struct("SetValue")
                .field("len", &text.len())
                .finish(),
        }
    }
}

/// A client asked for `action` on the node `id`. The app decides: the node may be gone or changed
/// since, and the window may not have the focus (S20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessRequest {
    pub id: AccessId,
    pub action: AccessAction,
}

/// The list of nodes and the ways through it. The children of a node are the ones that name it,
/// in the order of the list.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Tree {
    nodes: Vec<AccessNode>,
}

impl Tree {
    /// Without the nodes whose id is already there: going from one to the next would never end.
    pub(super) fn new(mut nodes: Vec<AccessNode>) -> Tree {
        let mut seen = HashSet::with_capacity(nodes.len());
        nodes.retain(|node| seen.insert(node.id));
        Tree { nodes }
    }

    pub(super) fn nodes(&self) -> &[AccessNode] {
        &self.nodes
    }

    pub(super) fn get(&self, id: AccessId) -> Option<&AccessNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// The children of `parent` (`None`: of the window).
    pub(super) fn children(
        &self,
        parent: Option<AccessId>,
    ) -> impl DoubleEndedIterator<Item = &AccessNode> {
        self.nodes.iter().filter(move |n| n.parent == parent)
    }

    /// The sibling after `node`, or before it.
    pub(super) fn sibling(&self, node: &AccessNode, after: bool) -> Option<&AccessNode> {
        let mut around = self.children(node.parent);
        if after {
            around.skip_while(|n| n.id != node.id).nth(1)
        } else {
            around.rfind(|n| n.id == node.id)?;
            around.next_back()
        }
    }

    /// The node under `p` (DIPs): the last one that holds it, since what is inside another, or
    /// drawn over it, comes after it.
    pub(super) fn at(&self, p: (f32, f32)) -> Option<&AccessNode> {
        self.nodes.iter().rfind(|n| n.rect.contains(p))
    }

    pub(super) fn focused(&self) -> Option<&AccessNode> {
        self.nodes.iter().find(|n| n.focus == AccessFocus::Has)
    }

    /// The list or the row of tabs `node` is a choice of, however deep it is in it.
    pub(super) fn container(&self, node: &AccessNode) -> Option<&AccessNode> {
        node.selected?;
        let mut up = node.parent.and_then(|id| self.get(id));
        while let Some(n) = up {
            if matches!(n.role, AccessRole::TabList | AccessRole::List) {
                return Some(n);
            }
            up = n.parent.and_then(|id| self.get(id));
        }
        None
    }

    /// The choices of the list `of`.
    pub(super) fn choices(&self, of: AccessId) -> impl Iterator<Item = &AccessNode> {
        self.nodes
            .iter()
            .filter(move |n| self.container(n).is_some_and(|list| list.id == of))
    }

    /// The place of `node` among the choices it belongs to, from 1, and how many there are.
    pub(super) fn position(&self, node: &AccessNode) -> Option<(usize, usize)> {
        node.selected?;
        let choices = || {
            self.children(node.parent)
                .filter(|n| n.role == node.role && n.selected.is_some())
        };
        let index = choices().position(|n| n.id == node.id)?;
        Some((index + 1, choices().count()))
    }
}

#[cfg(test)]
mod tests;
