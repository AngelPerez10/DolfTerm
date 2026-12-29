//! The split panes of a tab: a binary tree of panes, its pixel layout, separator drags, focus
//! moves between neighbours, hit testing (E12) and moving a pane (E17).
//!
//! Pure arithmetic in physical client pixels; no sessions, windows or GPU. The rects of a
//! [`PaneLayout`] are valid only until the tree next changes; a [`Separator`] names its split by
//! the panes on either side, so a stale one drags that same split or nothing.

mod drag;
mod geometry;
mod moves;
mod nodes;

use dolf_window::RectPx;

use geometry::{SEPARATOR_PX, bottom, fits, gap, overlap_x, overlap_y, right, separator_rect};
use nodes::{Kind, Node};

/// Most panes in one tab (E12).
pub const MAX_PANES: usize = 8;

/// Fewest columns a pane may have after a split or a separator drag (E12).
pub const MIN_COLS: u16 = 20;

/// Fewest rows a pane may have after a split or a separator drag (E12).
pub const MIN_ROWS: u16 = 5;

/// Identifies a pane within the app; the tree never makes ids up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PaneId(pub u64);

/// How a pane is split: `Right` puts the new pane to the right (a vertical separator), `Down`
/// below it (a horizontal separator).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplitDir {
    Right,
    Down,
}

/// A direction to move the focus to the neighbouring pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusDir {
    Left,
    Right,
    Up,
    Down,
}

/// The line between the two halves of a split.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Separator {
    pub rect: RectPx,
    /// The split whose halves it divides.
    pub dir: SplitDir,
    /// The split it belongs to, for [`PaneTree::drag`]: the last pane (in reading order) of its
    /// left or top half and the first pane of its right or bottom half. A split is the only
    /// boundary between those two consecutive panes, so this key names the same split (or none)
    /// whatever else is later split or closed.
    pub between: (PaneId, PaneId),
}

/// Where every pane and separator of a tree lies in an area.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PaneLayout {
    /// Every pane, in reading order.
    pub panes: Vec<(PaneId, RectPx)>,
    pub separators: Vec<Separator>,
}

/// What lies under a point of a [`PaneLayout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneHit {
    Pane(PaneId),
    /// An index into [`PaneLayout::separators`].
    Separator(usize),
}

/// A binary tree of panes kept in an arena; the root is node 0. It always holds at least one
/// pane.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneTree {
    nodes: Vec<Node>,
}

impl PaneTree {
    /// A tree with one pane.
    #[must_use]
    pub fn new(root: PaneId) -> Self {
        Self {
            nodes: vec![Node {
                kind: Kind::Leaf(root),
                parent: None,
            }],
        }
    }

    /// Every pane in reading order (left before right, top before bottom).
    #[must_use]
    pub fn leaves(&self) -> Vec<PaneId> {
        let mut out = Vec::with_capacity(self.nodes.len());
        self.walk(0, &mut |kind| {
            if let Kind::Leaf(id) = kind {
                out.push(id);
            }
        });
        out
    }

    /// How many panes the tree holds (at least 1).
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes
            .iter()
            .filter(|n| matches!(n.kind, Kind::Leaf(_)))
            .count()
    }

    /// Never true: a tree always holds a pane.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }

    #[must_use]
    pub fn contains(&self, pane: PaneId) -> bool {
        self.leaf(pane).is_some()
    }

    /// The side to split `rect` along so both halves stay as square as possible: `Right` when it
    /// is at least as wide as it is tall, else `Down`.
    #[must_use]
    pub fn auto_dir(rect: RectPx) -> SplitDir {
        if rect.w >= rect.h {
            SplitDir::Right
        } else {
            SplitDir::Down
        }
    }

    /// Splits `target` 50/50, putting `new` to its right or below it. Returns `false` and leaves
    /// the tree untouched when the tab already has [`MAX_PANES`], `target` is unknown, `new` is
    /// already in the tree, or either half would be smaller than [`MIN_COLS`] x [`MIN_ROWS`]
    /// cells of size `cell` in `area`.
    pub fn split(
        &mut self,
        target: PaneId,
        dir: SplitDir,
        new: PaneId,
        area: RectPx,
        cell: (u32, u32),
    ) -> bool {
        if self.len() >= MAX_PANES || self.contains(new) {
            return false;
        }
        let Some(t) = self.leaf(target) else {
            return false;
        };
        let mut next = self.clone();
        let (a, b) = (next.nodes.len(), next.nodes.len() + 1);
        next.nodes.push(Node {
            kind: Kind::Leaf(target),
            parent: Some(t),
        });
        next.nodes.push(Node {
            kind: Kind::Leaf(new),
            parent: Some(t),
        });
        next.nodes[t].kind = Kind::Split {
            dir,
            ratio: 0.5,
            a,
            b,
        };
        let rects = next.rects(area, SEPARATOR_PX);
        if !fits(rects[a], cell) || !fits(rects[b], cell) {
            return false;
        }
        *self = next;
        true
    }

    /// Removes `pane`: its sibling takes the parent's place, and the sibling's first pane (in
    /// reading order) is returned to take the focus. `None`, with the tree untouched, when
    /// `pane` is the root (the only pane) or unknown.
    pub fn remove(&mut self, pane: PaneId) -> Option<PaneId> {
        let leaf = self.leaf(pane)?;
        let parent = self.nodes[leaf].parent?;
        let Kind::Split { a, b, .. } = self.nodes[parent].kind else {
            return None;
        };
        let sibling = if a == leaf { b } else { a };
        self.nodes[parent].kind = self.nodes[sibling].kind;
        if let Kind::Split { a, b, .. } = self.nodes[parent].kind {
            self.nodes[a].parent = Some(parent);
            self.nodes[b].parent = Some(parent);
        }
        let map = self.compact();
        self.first_leaf(map[parent])
    }

    /// Lays the tree out in `area` with `sep_px`-wide separators between the halves of every
    /// split. Halves are whole pixels with no gaps; with no room every size is 0, never negative.
    #[must_use]
    pub fn layout(&self, area: RectPx, sep_px: u32) -> PaneLayout {
        let rects = self.rects(area, sep_px);
        let mut layout = PaneLayout::default();
        self.walk_nodes(0, &mut |i, kind| match kind {
            Kind::Leaf(id) => layout.panes.push((id, rects[i])),
            Kind::Split { dir, a, b, .. } => {
                let sep = separator_rect(rects[i], rects[a], dir, sep_px);
                if let (Some(first), Some(second)) = (self.last_leaf(a), self.first_leaf(b)) {
                    layout.separators.push(Separator {
                        rect: sep,
                        dir,
                        between: (first, second),
                    });
                }
            }
        });
        layout
    }

    /// The pane next to `from` in direction `dir`: of the panes whose facing edge is nearest
    /// `from` on that side and overlaps it, the one sharing the longest edge; on a tie the
    /// topmost or leftmost.
    #[must_use]
    pub fn neighbour(layout: &PaneLayout, from: PaneId, dir: FocusDir) -> Option<PaneId> {
        let f = layout.panes.iter().find(|(p, _)| *p == from)?.1;
        let mut best: Option<(i64, i64, i64, PaneId)> = None;
        for &(id, r) in &layout.panes {
            if id == from {
                continue;
            }
            let (gap, shared, coord) = match dir {
                FocusDir::Left => (
                    gap(right(r), i64::from(f.x)),
                    overlap_y(f, r),
                    i64::from(r.y),
                ),
                FocusDir::Right => (
                    gap(right(f), i64::from(r.x)),
                    overlap_y(f, r),
                    i64::from(r.y),
                ),
                FocusDir::Up => (
                    gap(bottom(r), i64::from(f.y)),
                    overlap_x(f, r),
                    i64::from(r.x),
                ),
                FocusDir::Down => (
                    gap(bottom(f), i64::from(r.y)),
                    overlap_x(f, r),
                    i64::from(r.x),
                ),
            };
            let Some(gap) = gap else { continue };
            if shared <= 0 {
                continue;
            }
            let better = best.is_none_or(|(g, s, c, _)| (gap, -shared, coord) < (g, -s, c));
            if better {
                best = Some((gap, shared, coord, id));
            }
        }
        best.map(|(_, _, _, id)| id)
    }

    /// What lies under `p`. A separator wins within its grab zone: up to `grab_px / 2` pixels
    /// either side of its line (±3 px for 6 px), along its whole length.
    #[must_use]
    pub fn hit(layout: &PaneLayout, p: (i32, i32), grab_px: u32) -> Option<PaneHit> {
        let (x, y) = (i64::from(p.0), i64::from(p.1));
        let mut best: Option<(i64, usize)> = None;
        for (i, s) in layout.separators.iter().enumerate() {
            let r = s.rect;
            let (across, thick, lo, hi, pos) = match s.dir {
                SplitDir::Right => (x, r.w, i64::from(r.y), bottom(r), y),
                SplitDir::Down => (y, r.h, i64::from(r.x), right(r), x),
            };
            if pos < lo || pos >= hi {
                continue;
            }
            let start = match s.dir {
                SplitDir::Right => i64::from(r.x),
                SplitDir::Down => i64::from(r.y),
            };
            let thick = i64::from(thick.max(0));
            if thick == 0 {
                continue;
            }
            let end = start + thick - 1;
            let dist = (start - across).max(across - end).max(0);
            let inside = 2 * dist <= i64::from(grab_px);
            if inside && best.is_none_or(|(d, _)| dist < d) {
                best = Some((dist, i));
            }
        }
        if let Some((_, i)) = best {
            return Some(PaneHit::Separator(i));
        }
        layout
            .panes
            .iter()
            .find(|(_, r)| r.contains(p))
            .map(|&(id, _)| PaneHit::Pane(id))
    }
}

#[cfg(test)]
mod tests;
