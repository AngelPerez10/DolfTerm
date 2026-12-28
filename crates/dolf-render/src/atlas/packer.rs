//! Which cells of the atlas each glyph takes, and which it gives up.

use std::collections::HashMap;

use super::{AtlasSlot, GlyphKey};

// ---------------------------------------------------------------------------------------------

/// Slot allocation and LRU bookkeeping, independent of the GPU.
///
/// Cells are numbered row-major (`cell = row * cols + col`), `0..capacity`. Each cell records
/// the glyph occupying it and the last frame that glyph was used (0 = empty; frames start at 1).
#[derive(Debug)]
pub(crate) struct Packer {
    pub(crate) capacity: u32,
    cols: u32,
    /// Current frame; incremented by `begin_frame` of the atlas.
    pub(crate) frame: u64,
    pub(super) entries: HashMap<GlyphKey, Entry>,
    cell_key: Vec<Option<GlyphKey>>,
    cell_frame: Vec<u64>,
    /// Every cell at or after `fresh` has never been used: the fast path while filling up.
    fresh: u32,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Entry {
    /// First (left) cell of the slot.
    cell: u32,
    last_frame: u64,
}

impl Packer {
    pub(crate) fn new(capacity: u32, cols: u32) -> Packer {
        Packer {
            capacity,
            cols,
            frame: 1,
            entries: HashMap::new(),
            cell_key: vec![None; capacity as usize],
            cell_frame: vec![0; capacity as usize],
            fresh: 0,
        }
    }

    /// Number of glyphs placed.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn slot(&self, cell: u32, wide: bool) -> AtlasSlot {
        // `layout` keeps cols and rows within the 16384 texture limit, so both fit in u16.
        let to_u16 = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
        AtlasSlot {
            x: to_u16(cell % self.cols),
            y: to_u16(cell / self.cols),
            width_cells: if wide { 2 } else { 1 },
        }
    }

    fn cells(cell: u32, wide: bool) -> std::ops::Range<u32> {
        cell..cell + if wide { 2 } else { 1 }
    }

    pub(crate) fn cell_of(&self, key: GlyphKey) -> Option<u32> {
        self.entries.get(&key).map(|e| e.cell)
    }

    /// Marks `key` as used in the current frame; its first cell if present.
    pub(crate) fn touch(&mut self, key: GlyphKey) -> Option<u32> {
        let frame = self.frame;
        let entry = self.entries.get_mut(&key)?;
        if entry.last_frame != frame {
            entry.last_frame = frame;
            for c in Self::cells(entry.cell, key.wide) {
                self.cell_frame[c as usize] = frame;
            }
        }
        Some(entry.cell)
    }

    /// Places a new glyph, evicting least recently used ones if needed. `None` if every
    /// candidate position holds a glyph used in the current frame.
    pub(crate) fn insert(&mut self, key: GlyphKey) -> Option<u32> {
        debug_assert!(!self.entries.contains_key(&key));
        let cell = self
            .take_fresh(key.wide)
            .or_else(|| self.evict_for(key.wide))?;
        // An evicting placement may cover never-used cells at `fresh` (a wide pair at the end
        // of the atlas): move `fresh` past it so the fast path never hands those cells out again.
        self.fresh = self.fresh.max(Self::cells(cell, key.wide).end);
        for c in Self::cells(cell, key.wide) {
            self.cell_key[c as usize] = Some(key);
            self.cell_frame[c as usize] = self.frame;
        }
        self.entries.insert(
            key,
            Entry {
                cell,
                last_frame: self.frame,
            },
        );
        Some(cell)
    }

    /// Whether a slot of the given width can start at `cell` (a wide one needs two cells of
    /// the same row).
    fn fits(&self, cell: u32, wide: bool) -> bool {
        if wide {
            cell % self.cols != self.cols - 1 && cell + 1 < self.capacity
        } else {
            cell < self.capacity
        }
    }

    fn take_fresh(&mut self, wide: bool) -> Option<u32> {
        let mut cell = self.fresh;
        if wide && cell < self.capacity && cell % self.cols == self.cols - 1 {
            // The skipped last cell of the row stays empty; `evict_for` finds it later.
            cell += 1;
        }
        if !self.fits(cell, wide) {
            return None;
        }
        self.fresh = cell + if wide { 2 } else { 1 };
        Some(cell)
    }

    /// Frees the position whose occupants were used least recently (empty cells count as never
    /// used; ties go to the lowest cell) and returns it, or `None` if every position holds a
    /// glyph of the current frame.
    fn evict_for(&mut self, wide: bool) -> Option<u32> {
        let mut best: Option<(u64, u32)> = None;
        for cell in 0..self.capacity {
            if !self.fits(cell, wide) {
                continue;
            }
            let score = Self::cells(cell, wide)
                .map(|c| self.cell_frame[c as usize])
                .max()
                .unwrap_or(0);
            if best.is_none_or(|(s, _)| score < s) {
                best = Some((score, cell));
                if score == 0 {
                    break;
                }
            }
        }
        let (score, cell) = best?;
        if score >= self.frame {
            return None;
        }
        for c in Self::cells(cell, wide) {
            if let Some(victim) = self.cell_key[c as usize] {
                self.evict(victim);
            }
        }
        Some(cell)
    }

    /// Rebuilds the occupancy from `entries` and checks it against `cell_key`/`cell_frame`:
    /// every cell has at most one owner, owners and frames agree, and no cell at or after
    /// `fresh` is occupied.
    #[cfg(test)]
    pub(super) fn check_invariants(&self) {
        let mut owner: Vec<Option<GlyphKey>> = vec![None; self.capacity as usize];
        for (key, entry) in &self.entries {
            assert!(self.fits(entry.cell, key.wide), "{key:?} at {}", entry.cell);
            for c in Self::cells(entry.cell, key.wide) {
                let slot = &mut owner[c as usize];
                assert!(slot.is_none(), "cell {c} owned by {slot:?} and {key:?}");
                *slot = Some(*key);
                assert_eq!(self.cell_frame[c as usize], entry.last_frame, "cell {c}");
                assert!(
                    c < self.fresh,
                    "occupied cell {c} at or after fresh {}",
                    self.fresh
                );
            }
        }
        assert_eq!(owner, self.cell_key);
        for (c, key) in self.cell_key.iter().enumerate() {
            if key.is_none() {
                assert_eq!(self.cell_frame[c], 0, "empty cell {c} has a frame");
            }
        }
    }

    fn evict(&mut self, key: GlyphKey) {
        if let Some(entry) = self.entries.remove(&key) {
            for c in Self::cells(entry.cell, key.wide) {
                self.cell_key[c as usize] = None;
                self.cell_frame[c as usize] = 0;
            }
        }
    }
}
