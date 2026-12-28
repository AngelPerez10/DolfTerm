use super::GlyphKey;
use super::packer::Packer;
use super::upload::layout;

fn key(ch: char, wide: bool) -> GlyphKey {
    GlyphKey {
        ch,
        bold: false,
        italic: false,
        wide,
    }
}

fn wide(ch: char) -> GlyphKey {
    key(ch, true)
}

fn narrow(ch: char) -> GlyphKey {
    key(ch, false)
}

/// Inserts `k` and checks the packer's invariants afterwards.
fn insert(p: &mut Packer, k: GlyphKey) -> Option<u32> {
    let cell = p.insert(k);
    p.check_invariants();
    cell
}

#[test]
fn wide_eviction_near_the_fresh_end_never_overlaps_a_later_glyph() {
    // Reviewer repro: a wide glyph placed by eviction over the never-used cell at `fresh`
    // must not leave that cell available to the fresh path.
    let mut p = Packer::new(4, 2);
    assert_eq!(insert(&mut p, narrow('a')), Some(0));
    assert_eq!(insert(&mut p, narrow('b')), Some(1));
    assert_eq!(insert(&mut p, narrow('c')), Some(2));
    p.frame += 1;
    p.touch(narrow('a'));
    p.touch(narrow('b'));
    assert_eq!(insert(&mut p, wide('W')), Some(2));
    // Every cell now holds a glyph of the current frame.
    assert_eq!(insert(&mut p, narrow('d')), None);
    assert_eq!(p.cell_of(wide('W')), Some(2));
    p.frame += 1;
    p.touch(narrow('a'));
    p.touch(narrow('b'));
    assert_eq!(insert(&mut p, narrow('d')), Some(2), "W is evicted whole");
    assert_eq!(insert(&mut p, narrow('e')), Some(3));
}

#[test]
fn wide_insert_evicting_half_of_a_wide_glyph_frees_all_of_it() {
    // One row of 4 cells: e(0), W(1-2), g(3), all from frame 1.
    let mut p = Packer::new(4, 4);
    assert_eq!(insert(&mut p, narrow('e')), Some(0));
    assert_eq!(insert(&mut p, wide('W')), Some(1));
    assert_eq!(insert(&mut p, narrow('g')), Some(3));
    p.frame += 1;
    // Ties go to the lowest position: cells 0-1, which evicts 'e' and the left half of W.
    assert_eq!(insert(&mut p, wide('X')), Some(0));
    assert!(p.cell_of(wide('W')).is_none());
    assert!(p.cell_of(narrow('e')).is_none());
    // A narrow glyph after the evicting wide insert takes the freed right half of W.
    assert_eq!(insert(&mut p, narrow('h')), Some(2));
    assert_eq!(
        insert(&mut p, narrow('i')),
        Some(3),
        "'g' (frame 1) is evicted"
    );
    assert_eq!(p.entries.len(), 3);
}

#[test]
fn narrow_insert_after_an_evicting_wide_insert_is_placed_apart() {
    let mut p = Packer::new(6, 3);
    for ch in "abcdef".chars() {
        insert(&mut p, narrow(ch));
    }
    p.frame += 1;
    p.touch(narrow('a'));
    let w = insert(&mut p, wide('W')).unwrap();
    let n = insert(&mut p, narrow('n')).unwrap();
    assert!(n < w || n > w + 1, "narrow {n} overlaps wide {w}");
}

#[test]
fn random_mixed_workload_keeps_every_cell_with_one_owner() {
    // 14 cells in rows of 4: the last row (cells 12-13) holds exactly one wide pair.
    let mut p = Packer::new(14, 4);
    let mut state: u32 = 0x2545_f491;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state
    };
    for _ in 0..5000 {
        let r = next();
        if r % 7 == 0 {
            p.frame += 1;
        }
        let ch = char::from(b'a' + u8::try_from(r % 20).unwrap());
        let k = key(ch, r & 0x100 != 0);
        if p.touch(k).is_none() {
            insert(&mut p, k);
        }
        p.check_invariants();
    }
}

#[test]
fn layout_is_close_to_square_and_bounded() {
    // 8x16 cells: 91 columns (728 px) by 46 rows (736 px).
    assert_eq!(layout(4096, 8, 16), Some((91, 46)));
    assert_eq!(layout(2, 8, 16), Some((2, 1)));
    assert_eq!(layout(4, 8, 16), Some((3, 2)));
    assert_eq!(layout(1, 8, 16), None);
    assert_eq!(layout(100_000_000, 8, 16), None);
}

#[test]
fn wide_glyph_skips_the_last_cell_of_a_row_and_reuses_it_later() {
    let mut p = Packer::new(6, 3);
    assert_eq!(p.insert(key('a', false)), Some(0));
    assert_eq!(p.insert(key('b', false)), Some(1));
    // Cell 2 is the last of row 0: the wide glyph goes to cells 3-4.
    assert_eq!(p.insert(key('W', true)), Some(3));
    assert_eq!(p.insert(key('c', false)), Some(5));
    // Fresh cells are exhausted; the skipped empty cell 2 is used before any eviction.
    assert_eq!(p.insert(key('d', false)), Some(2));
    assert_eq!(p.entries.len(), 5);
}

#[test]
fn evicting_a_wide_glyph_frees_both_cells() {
    let mut p = Packer::new(2, 2);
    assert_eq!(p.insert(key('W', true)), Some(0));
    p.frame += 1;
    assert_eq!(p.insert(key('a', false)), Some(0));
    assert_eq!(p.entries.len(), 1);
    assert_eq!(p.insert(key('b', false)), Some(1), "cell 1 was freed too");
}

#[test]
fn least_recent_frame_is_evicted_first() {
    let mut p = Packer::new(3, 3);
    p.insert(key('a', false));
    p.frame += 1;
    p.insert(key('b', false));
    p.frame += 1;
    p.insert(key('c', false));
    p.touch(key('a', false));
    p.frame += 1;
    // 'b' (frame 2) is older than 'a' (touched in frame 3) and 'c' (frame 3).
    assert_eq!(p.insert(key('d', false)), Some(1));
    assert!(p.cell_of(key('b', false)).is_none());
}
