mod blocks;
mod lines;

use super::blocks::eighths;
use super::*;

fn px(c: &[u8], w: u32, x: u32, y: u32) -> u8 {
    c[(y * w + x) as usize]
}

fn rows_covered(c: &[u8], w: u32, h: u32) -> Vec<u32> {
    (0..h)
        .filter(|&y| (0..w).all(|x| px(c, w, x, y) == 255))
        .collect()
}

fn cols_covered(c: &[u8], w: u32, h: u32) -> Vec<u32> {
    (0..w)
        .filter(|&x| (0..h).all(|y| px(c, w, x, y) == 255))
        .collect()
}

#[test]
fn tiny_and_degenerate_cells_never_panic() {
    for code in 0x2580u32..=0x259F {
        let ch = char::from_u32(code).unwrap();
        for (w, h) in [(1, 1), (1, 2), (2, 1), (3, 5), (4, 8)] {
            assert_eq!(coverage(ch, w, h).unwrap().len(), (w * h) as usize);
        }
        assert!(coverage(ch, 0, 5).is_none());
        assert!(coverage(ch, 5, 0).is_none());
        // A cell whose pixel count does not fit in u32 is refused, not a panic.
        assert!(coverage(ch, 70_000, 70_000).is_none());
    }
    // No overflow in the eighths product either.
    assert_eq!(eighths(u32::MAX, 8), u32::MAX);
    assert_eq!(eighths(u32::MAX, 4), 1 << 31);
}

#[test]
fn non_box_chars_are_none() {
    for ch in ['a', '\u{24FF}', '\u{25A0}'] {
        assert!(coverage(ch, 9, 19).is_none());
        assert!(!is_box_glyph(ch));
    }
    assert!(is_box_glyph('\u{2500}') && is_box_glyph('\u{259F}'));
}

fn box_chars() -> impl Iterator<Item = char> {
    (0x2500u32..=0x257F).map(|c| char::from_u32(c).unwrap())
}

/// Antialiased shapes: the rounded corners and the diagonals.
fn is_curved(ch: char) -> bool {
    (0x256D..=0x2573).contains(&(ch as u32))
}

#[test]
fn every_box_char_has_a_shape() {
    let (w, h) = (9, 19);
    for ch in box_chars() {
        let c = coverage(ch, w, h).unwrap_or_else(|| panic!("{ch} has no shape"));
        assert!(c.iter().any(|&v| v > 0), "{ch} is empty");
        if !is_curved(ch) {
            assert!(c.iter().all(|&v| v == 0 || v == 255), "{ch} is not binary");
        }
    }
}

#[test]
fn box_chars_survive_tiny_cells() {
    for ch in box_chars() {
        for (w, h) in [(1, 1), (2, 3), (4, 8), (1, 19), (9, 1)] {
            let c = coverage(ch, w, h).unwrap_or_else(|| panic!("{ch} {w}x{h}"));
            assert_eq!(c.len(), (w * h) as usize);
        }
        assert!(coverage(ch, 70_000, 70_000).is_none());
    }
}
