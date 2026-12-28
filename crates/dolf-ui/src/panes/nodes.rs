//! The tree itself: its nodes, the leaves of a subtree and what each one measures.

use dolf_window::RectPx;

use super::geometry::{along, clamp_sep, split_size};
use super::{PaneId, PaneTree, SplitDir};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Leaf(PaneId),
    /// `a` is the left or top half; `ratio` is its share of the space without the separator.
    Split {
        dir: SplitDir,
        ratio: f32,
        a: usize,
        b: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Node {
    pub(super) kind: Kind,
    pub(super) parent: Option<usize>,
}

impl PaneTree {
    pub(super) fn leaf(&self, pane: PaneId) -> Option<usize> {
        self.nodes.iter().position(|n| n.kind == Kind::Leaf(pane))
    }

    /// The split node whose halves meet between `between.0` and `between.1`.
    pub(super) fn split_between(&self, between: (PaneId, PaneId)) -> Option<usize> {
        self.nodes.iter().position(|n| match n.kind {
            Kind::Split { a, b, .. } => {
                self.last_leaf(a) == Some(between.0) && self.first_leaf(b) == Some(between.1)
            }
            Kind::Leaf(_) => false,
        })
    }

    pub(super) fn last_leaf(&self, mut i: usize) -> Option<PaneId> {
        loop {
            match self.nodes.get(i)?.kind {
                Kind::Leaf(id) => return Some(id),
                Kind::Split { b, .. } => i = b,
            }
        }
    }

    pub(super) fn first_leaf(&self, mut i: usize) -> Option<PaneId> {
        loop {
            match self.nodes.get(i)?.kind {
                Kind::Leaf(id) => return Some(id),
                Kind::Split { a, .. } => i = a,
            }
        }
    }

    /// Visits every node from `i` in reading order (a split before its halves).
    pub(super) fn walk(&self, i: usize, f: &mut impl FnMut(Kind)) {
        self.walk_nodes(i, &mut |_, kind| f(kind));
    }

    pub(super) fn walk_nodes(&self, i: usize, f: &mut impl FnMut(usize, Kind)) {
        let Some(node) = self.nodes.get(i) else {
            return;
        };
        f(i, node.kind);
        if let Kind::Split { a, b, .. } = node.kind {
            self.walk_nodes(a, f);
            self.walk_nodes(b, f);
        }
    }

    pub(super) fn subtree_leaves(&self, i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        self.walk_nodes(i, &mut |j, kind| {
            if matches!(kind, Kind::Leaf(_)) {
                out.push(j);
            }
        });
        out
    }

    /// The rectangle of every node, indexed like the arena.
    pub(super) fn rects(&self, area: RectPx, sep_px: u32) -> Vec<RectPx> {
        let mut rects = vec![RectPx::default(); self.nodes.len()];
        let root = RectPx {
            w: area.w.max(0),
            h: area.h.max(0),
            ..area
        };
        self.place(0, root, sep_px, &mut rects);
        rects
    }

    fn place(&self, i: usize, r: RectPx, sep_px: u32, rects: &mut [RectPx]) {
        let Some(node) = self.nodes.get(i) else {
            return;
        };
        rects[i] = r;
        let Kind::Split { dir, ratio, a, b } = node.kind else {
            return;
        };
        let (_, span) = along(r, dir);
        let sep = clamp_sep(sep_px, span);
        let avail = (span - sep).max(0);
        let first = split_size(avail, ratio);
        let second = avail - first;
        let (ra, rb) = match dir {
            SplitDir::Right => (
                RectPx { w: first, ..r },
                RectPx {
                    x: r.x.saturating_add(first + sep),
                    w: second,
                    ..r
                },
            ),
            SplitDir::Down => (
                RectPx { h: first, ..r },
                RectPx {
                    y: r.y.saturating_add(first + sep),
                    h: second,
                    ..r
                },
            ),
        };
        self.place(a, ra, sep_px, rects);
        self.place(b, rb, sep_px, rects);
    }

    pub(super) fn set_ratio(&mut self, node: usize, size: i32, avail: i32) {
        if let Some(Node {
            kind: Kind::Split { ratio, .. },
            ..
        }) = self.nodes.get_mut(node)
        {
            #[allow(clippy::cast_possible_truncation)]
            let r = if avail > 0 {
                (f64::from(size) / f64::from(avail)) as f32
            } else {
                0.5
            };
            *ratio = r.clamp(0.0, 1.0);
        }
    }

    /// Drops unreachable nodes, renumbering the arena from the root; returns the new index of
    /// every old node (`usize::MAX` for a dropped one).
    pub(super) fn compact(&mut self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.nodes.len());
        self.walk_nodes(0, &mut |i, _| order.push(i));
        let mut map = vec![usize::MAX; self.nodes.len()];
        for (new, &old) in order.iter().enumerate() {
            map[old] = new;
        }
        let nodes = order
            .iter()
            .map(|&old| {
                let n = self.nodes[old];
                let kind = match n.kind {
                    Kind::Split { dir, ratio, a, b } => Kind::Split {
                        dir,
                        ratio,
                        a: map[a],
                        b: map[b],
                    },
                    leaf @ Kind::Leaf(_) => leaf,
                };
                Node {
                    kind,
                    parent: n.parent.map(|p| map[p]),
                }
            })
            .collect();
        self.nodes = nodes;
        map
    }
}
