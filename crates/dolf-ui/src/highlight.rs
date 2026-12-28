//! The colours of the search matches in a pane's frame.

use dolf_term::{CellFlags, RenderFrame, Rgb, TextMatch};

/// Text and background of a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Paint {
    fg: Rgb,
    bg: Rgb,
}

/// Every match.
const MATCH: Paint = Paint {
    fg: Rgb {
        r: 0xff,
        g: 0xff,
        b: 0xff,
    },
    bg: Rgb {
        r: 0x5c,
        g: 0x47,
        b: 0x00,
    },
};
/// The current match.
const CURRENT: Paint = Paint {
    fg: Rgb { r: 0, g: 0, b: 0 },
    bg: Rgb {
        r: 0xff,
        g: 0xc8,
        b: 0x33,
    },
};

/// Paints `matches` in `frame`, whose first row shows the line `top` (numbered as in
/// [`TextMatch`]); `current` gets its own colours. What is off the frame is not painted.
pub fn overlay_matches(
    frame: &mut RenderFrame,
    top: u64,
    matches: &[TextMatch],
    current: Option<TextMatch>,
) {
    let cols = usize::from(frame.cols);
    if cols == 0 {
        return;
    }
    let bottom = top.saturating_add(u64::from(frame.rows));
    for m in matches {
        let paint = if current == Some(*m) { CURRENT } else { MATCH };
        for line in m.start.line.max(top)..m.end.line.saturating_add(1).min(bottom) {
            let from = if line == m.start.line {
                usize::from(m.start.col)
            } else {
                0
            };
            let to = if line == m.end.line {
                usize::from(m.end.col).min(cols - 1)
            } else {
                cols - 1
            };
            // Less than the rows of the frame.
            let row = usize::try_from(line - top).unwrap_or_default();
            let base = row * cols;
            let cells = frame.cells.get_mut(base + from..=base + to);
            for cell in cells.unwrap_or_default() {
                // Concealed text stays concealed.
                if !cell.flags.contains(CellFlags::HIDDEN) {
                    (cell.fg, cell.bg) = (paint.fg, paint.bg);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dolf_term::{MatchPoint, RenderCell};

    fn frame(cols: u16, rows: u16) -> RenderFrame {
        let plain = Rgb { r: 1, g: 2, b: 3 };
        let cell = RenderCell {
            ch: 'x',
            fg: plain,
            bg: plain,
            flags: CellFlags::default(),
        };
        RenderFrame {
            cols,
            rows,
            cells: vec![cell; usize::from(cols) * usize::from(rows)],
            cursor: None,
        }
    }

    fn found(from: (u64, u16), to: (u64, u16)) -> TextMatch {
        let point = |(line, col)| MatchPoint { line, col };
        TextMatch {
            start: point(from),
            end: point(to),
        }
    }

    /// The cells painted as `paint`, as (row, col).
    fn painted(f: &RenderFrame, paint: Paint) -> Vec<(u16, u16)> {
        (0..f.rows)
            .flat_map(|r| (0..f.cols).map(move |c| (r, c)))
            .filter(|&(r, c)| f.row(r)[usize::from(c)].bg == paint.bg)
            .collect()
    }

    #[test]
    fn matches_are_painted_where_they_are_and_the_current_one_apart() {
        let mut f = frame(5, 3);
        let current = found((101, 3), (102, 0));
        let all = [found((100, 1), (100, 2)), current];
        overlay_matches(&mut f, 100, &all, Some(current));
        assert_eq!(painted(&f, MATCH), [(0, 1), (0, 2)]);
        assert_eq!(painted(&f, CURRENT), [(1, 3), (1, 4), (2, 0)]);
        // The characters stay.
        assert!(f.cells.iter().all(|c| c.ch == 'x'));
    }

    #[test]
    fn matches_partly_or_wholly_off_the_frame_never_panic() {
        let mut f = frame(5, 2);
        let all = [
            found((98, 4), (100, 0)),
            found((101, 4), (103, 2)),
            found((3, 0), (3, 1)),
            found((500, 0), (500, 1)),
            found((100, 3), (100, 90)),
        ];
        overlay_matches(&mut f, 100, &all, None);
        assert_eq!(painted(&f, MATCH), [(0, 0), (0, 3), (0, 4), (1, 4)]);
        overlay_matches(&mut RenderFrame::default(), 0, &all, None);
    }

    #[test]
    fn concealed_text_is_not_revealed() {
        let mut f = frame(3, 1);
        f.cells[1].flags = CellFlags::HIDDEN;
        overlay_matches(&mut f, 0, &[found((0, 0), (0, 2))], None);
        assert_eq!(painted(&f, MATCH), [(0, 0), (0, 2)]);
    }
}
