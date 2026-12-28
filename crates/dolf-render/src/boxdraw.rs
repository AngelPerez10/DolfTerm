//! Hand-drawn rasteriser for box drawing (U+2500..U+257F) and block elements (U+2580..U+259F).
//!
//! The font's own outlines leave seams between neighbouring cells, so these glyphs are drawn on
//! the CPU. Coverage is returned row by row, one byte per pixel. Straight shapes (blocks,
//! quadrants, light/heavy/double/dashed lines) are whole-pixel rectangles at 0 or 255; rounded
//! corners and diagonals are antialiased with 4x4 supersampling.
//!
//! Lines are `t = max(1, (w + 4) / 8)` pixels thick (light) or `max(t + 1, 2t)` (heavy), centred
//! at `(n - thickness) / 2` on both axes; a double line is two light strokes with a `t`-pixel
//! gap, centred as a whole. The formulas depend only on the cell size, so arms of neighbouring
//! cells line up exactly.

mod blocks;
mod curves;
mod lines;

use blocks::block_shape;
use curves::{arc, diagonal};
use lines::{Line, arm_rects, arms, dash_rects, double_rects};

/// First code point handled by this module (box drawing).
const FIRST: u32 = 0x2500;

/// Last code point handled by this module (block elements).
const LAST: u32 = 0x259F;

/// Whether `ch` belongs to the box-drawing and block-element ranges.
pub(crate) fn is_box_glyph(ch: char) -> bool {
    (FIRST..=LAST).contains(&(ch as u32))
}

/// A pixel rectangle `x0..x1` by `y0..y1`.
#[derive(Clone, Copy)]
struct Rect {
    x0: u32,
    x1: u32,
    y0: u32,
    y1: u32,
}

fn rect((x0, x1): (u32, u32), (y0, y1): (u32, u32)) -> Rect {
    Rect { x0, x1, y0, y1 }
}

/// Draws the box-drawing character `code` (U+2500..U+257F) into the zeroed `out`.
fn draw_box(code: u32, out: &mut [u8], w: u32, h: u32) {
    let arms = arms(code);
    let rects = match code {
        0x2504..=0x250B | 0x254C..=0x254F => dash_rects(code, arms, w, h),
        0x256D..=0x2570 => return arc(code, out, w, h),
        0x2571..=0x2573 => return diagonal(code, out, w, h),
        _ if arms.contains(&Line::Double) => double_rects(arms, w, h),
        _ => arm_rects(arms, w, h),
    };
    for r in rects {
        fill(out, w, h, r);
    }
}

/// Sets the pixels of `r`, clipped to the `w` by `h` cell, to full coverage.
fn fill(out: &mut [u8], w: u32, h: u32, r: Rect) {
    let (x1, y1) = (r.x1.min(w), r.y1.min(h));
    if r.x0 >= x1 {
        return;
    }
    for y in r.y0..y1 {
        let row = y as usize * w as usize;
        out[row + r.x0 as usize..row + x1 as usize].fill(255);
    }
}

/// Coverage of `ch` for a `width` by `height` cell, row by row (`width * height` bytes).
///
/// `None` when `ch` is not a box glyph, or the cell is empty or too large to address.
pub(crate) fn coverage(ch: char, width: u32, height: u32) -> Option<Vec<u8>> {
    if !is_box_glyph(ch) || width == 0 || height == 0 {
        return None;
    }
    let len = usize::try_from(width.checked_mul(height)?).ok()?;
    let code = ch as u32;
    let mut out = vec![0; len];
    if code < 0x2580 {
        draw_box(code, &mut out, width, height);
    } else {
        let (rects, shade) = block_shape(code, width, height);
        out.fill(shade);
        for r in rects {
            fill(&mut out, width, height, r);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests;
