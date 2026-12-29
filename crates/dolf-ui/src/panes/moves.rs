//! Moving a pane to another place of its tree (E17). The caller checks that it has room there.

use super::nodes::{Kind, Node};
use super::{FocusDir, PaneId, PaneTree, SplitDir};

impl PaneTree {
    /// The panes `a` and `b` change places, each with the size of the other. `false`, with the
    /// tree untouched, if either is unknown or they are the same.
    pub fn swap(&mut self, a: PaneId, b: PaneId) -> bool {
        let (Some(at_a), Some(at_b)) = (self.leaf(a), self.leaf(b)) else {
            return false;
        };
        self.nodes[at_a].kind = Kind::Leaf(b);
        self.nodes[at_b].kind = Kind::Leaf(a);
        a != b
    }

    /// Takes `pane` out, as [`PaneTree::remove`], and puts it on the `side` of `target`, which
    /// gives it half of its place. `false`, with the tree untouched, if either is unknown or they
    /// are the same.
    pub fn move_beside(&mut self, pane: PaneId, target: PaneId, side: FocusDir) -> bool {
        if pane == target || !self.contains(target) || self.remove(pane).is_none() {
            return false;
        }
        let Some(split) = self.leaf(target) else {
            return false;
        };
        let (dir, halves) = match side {
            FocusDir::Left => (SplitDir::Right, [pane, target]),
            FocusDir::Right => (SplitDir::Right, [target, pane]),
            FocusDir::Up => (SplitDir::Down, [pane, target]),
            FocusDir::Down => (SplitDir::Down, [target, pane]),
        };
        let a = self.nodes.len();
        self.nodes.extend(halves.map(|half| Node {
            kind: Kind::Leaf(half),
            parent: Some(split),
        }));
        self.nodes[split].kind = Kind::Split {
            dir,
            ratio: 0.5,
            a,
            b: a + 1,
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use dolf_window::RectPx;

    use super::*;

    const A: PaneId = PaneId(1);
    const B: PaneId = PaneId(2);
    const C: PaneId = PaneId(3);
    const D: PaneId = PaneId(4);
    const AREA: RectPx = RectPx {
        x: 0,
        y: 0,
        w: 1001,
        h: 601,
    };

    /// `[A | [B / C]]`: 500 px each half, and 300 px each quarter.
    fn tree() -> PaneTree {
        let mut t = PaneTree::new(A);
        assert!(t.split(A, SplitDir::Right, B, AREA, (10, 20)));
        assert!(t.split(B, SplitDir::Down, C, AREA, (10, 20)));
        t
    }

    fn rect(t: &PaneTree, pane: PaneId) -> (i32, i32, i32, i32) {
        let panes = t.layout(AREA, 1).panes;
        let (_, r) = panes.into_iter().find(|(id, _)| *id == pane).unwrap();
        (r.x, r.y, r.w, r.h)
    }

    /// The tree is whole: every pane once, and each closes well.
    fn check(t: &PaneTree, leaves: &[PaneId]) {
        assert_eq!(t.leaves(), leaves);
        for &pane in leaves {
            let mut without = t.clone();
            assert_eq!(without.remove(pane).is_some(), leaves.len() > 1);
            assert_eq!(without.len(), (leaves.len() - 1).max(1));
        }
    }

    #[test]
    fn two_panes_change_places_and_sizes() {
        let mut t = tree();
        let (a, c) = (rect(&t, A), rect(&t, C));
        assert!(t.swap(A, C));
        check(&t, &[C, B, A]);
        assert_eq!((rect(&t, C), rect(&t, A)), (a, c));
        assert!(t.swap(C, A));
        assert_eq!(t, tree());
        assert!(!t.swap(A, A) && !t.swap(A, D) && !t.swap(D, A));
        assert_eq!(t, tree());
    }

    #[test]
    fn a_pane_goes_to_the_side_it_is_taken_to() {
        for (side, leaves, moved) in [
            (FocusDir::Left, [C, A, B], (0, 0, 250, 601)),
            (FocusDir::Right, [A, C, B], (251, 0, 249, 601)),
            (FocusDir::Up, [C, A, B], (0, 0, 500, 300)),
            (FocusDir::Down, [A, C, B], (0, 301, 500, 300)),
        ] {
            let mut t = tree();
            assert!(t.move_beside(C, A, side));
            check(&t, &leaves);
            assert_eq!(rect(&t, C), moved, "{side:?}");
            // Its old neighbour takes the place it left.
            assert_eq!(rect(&t, B), (501, 0, 500, 601), "{side:?}");
        }
    }

    #[test]
    fn a_pane_goes_beside_its_own_neighbour() {
        let mut t = tree();
        assert!(t.move_beside(C, B, FocusDir::Right));
        check(&t, &[A, B, C]);
        assert_eq!(rect(&t, B), (501, 0, 250, 601));
        assert_eq!(rect(&t, C), (752, 0, 249, 601));
        // The only two of a tab.
        let mut t = PaneTree::new(A);
        assert!(t.split(A, SplitDir::Right, B, AREA, (10, 20)));
        assert!(t.move_beside(A, B, FocusDir::Down));
        check(&t, &[B, A]);
        assert_eq!(rect(&t, A), (0, 301, 1001, 300));
    }

    #[test]
    fn a_move_that_makes_no_sense_changes_nothing() {
        let mut t = tree();
        assert!(!t.move_beside(A, A, FocusDir::Left));
        assert!(!t.move_beside(A, D, FocusDir::Left));
        assert!(!t.move_beside(D, A, FocusDir::Left));
        assert_eq!(t, tree());
        assert!(!PaneTree::new(A).move_beside(A, B, FocusDir::Left));
    }
}
