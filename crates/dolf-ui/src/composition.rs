//! Inline IME composition overlay. The composition is only ever drawn, never sent to the PTY
//! (S13): the committed text travels as ordinary text events.

use dolf_term::{CellFlags, CursorShape, RenderCursor, RenderFrame};
use unicode_width::UnicodeWidthChar;

/// Most characters of a composition that are drawn; the rest is ignored (S13).
const MAX_COMPOSITION_CHARS: usize = 256;

/// The provisional text of an IME and the caret inside it. Its `Debug` output prints only
/// how many characters the text has, never the text (S13).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Composition {
    pub text: String,
    /// Caret position, in characters from the start of `text`.
    pub cursor: usize,
}

impl std::fmt::Debug for Composition {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Composition")
            .field("chars", &self.text.chars().count())
            .field("cursor", &self.cursor)
            .finish()
    }
}

/// Draws `comp` underlined from cell `at` (`(row, col)`) to the right, cutting what does not
/// fit in the row, and moves the frame cursor to the composition caret. An empty composition
/// leaves the frame untouched.
pub fn overlay_composition(frame: &mut RenderFrame, comp: &Composition, at: (u16, u16)) {
    if comp.text.is_empty() {
        return;
    }
    let (row, start) = at;
    if row >= frame.rows || start >= frame.cols {
        return;
    }
    let cols = usize::from(frame.cols);
    let base = usize::from(row) * cols;
    let start = usize::from(start);
    let mut col = start;
    let mut caret = None;
    let mut drawn = 0;
    for (i, ch) in comp.text.chars().take(MAX_COMPOSITION_CHARS).enumerate() {
        if i == comp.cursor {
            caret = Some(col);
        }
        drawn = i + 1;
        let w = ch.width().unwrap_or(0);
        if w == 0 {
            continue;
        }
        if col + w > cols {
            break;
        }
        // Do not leave half of an overwritten wide character behind.
        if col == start && col > 0 {
            blank_if_spacer(frame, base + col, base + col - 1);
        }
        let flags = if w == 2 {
            CellFlags::UNDERLINE | CellFlags::WIDE
        } else {
            CellFlags::UNDERLINE
        };
        if let Some(c) = frame.cells.get_mut(base + col) {
            c.ch = ch;
            c.flags = flags;
        }
        if w == 2
            && let Some(c) = frame.cells.get_mut(base + col + 1)
        {
            c.ch = ' ';
            c.flags = CellFlags::UNDERLINE | CellFlags::WIDE_SPACER;
        }
        col += w;
    }
    // The overlay ended on the first half of an underlying wide cell: blank the orphan.
    if col < cols
        && frame
            .cells
            .get(base + col)
            .is_some_and(|c| c.flags.contains(CellFlags::WIDE_SPACER))
        && let Some(c) = frame.cells.get_mut(base + col)
    {
        c.ch = ' ';
        c.flags = CellFlags::default();
    }
    let caret = if comp.cursor >= drawn {
        col
    } else {
        caret.unwrap_or(col)
    };
    let caret = caret.min(cols - 1);
    let shape = frame.cursor.map_or(CursorShape::Beam, |c| c.shape);
    frame.cursor = u16::try_from(caret)
        .ok()
        .map(|c| RenderCursor { row, col: c, shape });
}

/// If cell `at` is a wide-character spacer, blanks the wide cell `owner` before it.
fn blank_if_spacer(frame: &mut RenderFrame, at: usize, owner: usize) {
    if frame
        .cells
        .get(at)
        .is_some_and(|c| c.flags.contains(CellFlags::WIDE_SPACER))
        && let Some(c) = frame.cells.get_mut(owner)
    {
        c.ch = ' ';
        c.flags = CellFlags::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolf_term::{RenderCell, Rgb};

    #[test]
    fn debug_never_shows_the_composition() {
        let comp = Composition {
            text: "secret\u{306b}".to_owned(),
            cursor: 2,
        };
        assert_eq!(format!("{comp:?}"), "Composition { chars: 7, cursor: 2 }");
    }

    fn frame(cols: u16, rows: u16) -> RenderFrame {
        let cell = RenderCell {
            ch: ' ',
            fg: Rgb::default(),
            bg: Rgb::default(),
            flags: CellFlags::default(),
        };
        RenderFrame {
            cols,
            rows,
            cells: vec![cell; usize::from(cols) * usize::from(rows)],
            cursor: Some(RenderCursor {
                row: 1,
                col: 2,
                shape: CursorShape::Block,
            }),
        }
    }

    fn comp(text: &str, cursor: usize) -> Composition {
        Composition {
            text: text.to_string(),
            cursor,
        }
    }

    #[test]
    fn composition_is_underlined_at_the_cursor() {
        let mut f = frame(10, 2);
        overlay_composition(&mut f, &comp("ab", 2), (1, 2));
        let row = f.row(1);
        assert_eq!((row[2].ch, row[3].ch), ('a', 'b'));
        assert!(row[2].flags.contains(CellFlags::UNDERLINE));
        assert!(row[3].flags.contains(CellFlags::UNDERLINE));
        assert_eq!(f.cursor.map(|c| (c.row, c.col)), Some((1, 4)));
    }

    #[test]
    fn caret_follows_the_composition_cursor() {
        let mut f = frame(10, 2);
        overlay_composition(&mut f, &comp("abc", 1), (1, 2));
        assert_eq!(f.cursor.map(|c| c.col), Some(3));
    }

    #[test]
    fn wide_composition_uses_two_cells() {
        let mut f = frame(10, 2);
        overlay_composition(&mut f, &comp("漢", 1), (0, 0));
        let row = f.row(0);
        assert_eq!(row[0].ch, '漢');
        assert!(row[0].flags.contains(CellFlags::WIDE));
        assert!(row[1].flags.contains(CellFlags::WIDE_SPACER));
        assert_eq!(f.cursor.map(|c| c.col), Some(2));
    }

    #[test]
    fn composition_is_cut_at_row_end() {
        let mut f = frame(10, 2);
        overlay_composition(&mut f, &comp("abcd", 4), (0, 8));
        let row = f.row(0);
        assert_eq!((row[8].ch, row[9].ch), ('a', 'b'));
        assert_eq!(f.row(1)[0].ch, ' ', "never wraps to the next row");
        assert_eq!(f.cursor.map(|c| c.col), Some(9));
    }

    #[test]
    fn wide_char_that_does_not_fit_is_cut() {
        let mut f = frame(10, 1);
        overlay_composition(&mut f, &comp("a漢", 2), (0, 8));
        assert_eq!(f.row(0)[8].ch, 'a');
        assert_eq!(f.row(0)[9].ch, ' ');
    }

    #[test]
    fn cancelled_composition_clears_overlay() {
        let original = frame(10, 2);
        let mut f = original.clone();
        overlay_composition(&mut f, &Composition::default(), (1, 2));
        assert_eq!(f.cells, original.cells);
        assert_eq!(f.cursor, original.cursor);
    }

    #[test]
    fn overwriting_half_a_wide_char_blanks_the_other_half() {
        let mut f = frame(6, 1);
        f.cells[1].ch = '漢';
        f.cells[1].flags = CellFlags::WIDE;
        f.cells[2].flags = CellFlags::WIDE_SPACER;
        overlay_composition(&mut f, &comp("x", 1), (0, 2));
        assert_eq!(f.row(0)[1].ch, ' ');
        assert!(!f.row(0)[1].flags.contains(CellFlags::WIDE));
    }
}
