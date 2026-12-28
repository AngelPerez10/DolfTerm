//! Block elements (U+2580..U+259F): eighths, halves, quadrants and shades.

use super::Rect;

/// Quadrant bits.
const TL: u8 = 1;

const TR: u8 = 2;

const BL: u8 = 4;

const BR: u8 = 8;

/// `k` eighths of `n` pixels, rounded, with a minimum of one pixel when `k > 0` and `n > 0`.
pub(super) fn eighths(n: u32, k: u32) -> u32 {
    if k == 0 || n == 0 {
        return 0;
    }
    // u64 so that no cell size can overflow the product.
    let e = (u64::from(n) * u64::from(k) + 4) / 8;
    u32::try_from(e).unwrap_or(n).clamp(1, n)
}

/// Rectangles covering the block element at full intensity, plus a uniform shade (0 when
/// unused).
pub(super) fn block_shape(code: u32, w: u32, h: u32) -> (Vec<Rect>, u8) {
    let (hw, hh) = (w / 2, h / 2);
    let full = Rect {
        x0: 0,
        x1: w,
        y0: 0,
        y1: h,
    };
    let one = |r: Rect| (vec![r], 0);
    match code {
        0x2580 => one(Rect { y1: hh, ..full }),
        // Lower half is the exact complement of the upper half, whatever the parity.
        0x2584 => one(Rect { y0: hh, ..full }),
        0x2581..=0x2587 => {
            let e = eighths(h, code - 0x2580);
            one(Rect { y0: h - e, ..full })
        }
        0x2588 => one(full),
        // Left half is the exact complement of the right half.
        0x258C => one(Rect { x1: hw, ..full }),
        0x2589..=0x258F => {
            let e = eighths(w, 0x2590 - code);
            one(Rect { x1: e, ..full })
        }
        0x2590 => one(Rect { x0: hw, ..full }),
        0x2591 => (Vec::new(), 64),
        0x2592 => (Vec::new(), 128),
        0x2593 => (Vec::new(), 191),
        0x2594 => one(Rect {
            y1: eighths(h, 1),
            ..full
        }),
        0x2595 => one(Rect {
            x0: w - eighths(w, 1),
            ..full
        }),
        0x2596..=0x259F => {
            let mask = match code {
                0x2596 => BL,
                0x2597 => BR,
                0x2598 => TL,
                0x2599 => TL | BL | BR,
                0x259A => TL | BR,
                0x259B => TL | TR | BL,
                0x259C => TL | TR | BR,
                0x259D => TR,
                0x259E => TR | BL,
                _ => TR | BL | BR,
            };
            let quads = [
                (
                    TL,
                    Rect {
                        x1: hw,
                        y1: hh,
                        ..full
                    },
                ),
                (
                    TR,
                    Rect {
                        x0: hw,
                        y1: hh,
                        ..full
                    },
                ),
                (
                    BL,
                    Rect {
                        x1: hw,
                        y0: hh,
                        ..full
                    },
                ),
                (
                    BR,
                    Rect {
                        x0: hw,
                        y0: hh,
                        ..full
                    },
                ),
            ];
            let rects = quads
                .into_iter()
                .filter(|(bit, _)| mask & bit != 0)
                .map(|(_, r)| r)
                .collect();
            (rects, 0)
        }
        _ => (Vec::new(), 0),
    }
}
