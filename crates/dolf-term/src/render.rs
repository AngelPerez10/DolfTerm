//! Read API for the renderer: copies the visible screen into a reusable [`RenderFrame`] with
//! colours already resolved (palette plus OSC 4/10/11 overrides, inverse applied).
use crate::palette;
use crate::terminal::Terminal;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::COUNT as COLOR_COUNT;
use alacritty_terminal::vte::ansi::{Color, CursorShape as EngineShape, NamedColor};
use std::ops::BitOr;

/// 24-bit colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// Cell style bits exposed to the renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CellFlags(u16);

impl CellFlags {
    pub const BOLD: CellFlags = CellFlags(1);
    pub const ITALIC: CellFlags = CellFlags(1 << 1);
    pub const UNDERLINE: CellFlags = CellFlags(1 << 2);
    pub const STRIKEOUT: CellFlags = CellFlags(1 << 3);
    pub const DIM: CellFlags = CellFlags(1 << 4);
    /// Informational: fg/bg are already swapped in the cell.
    pub const INVERSE: CellFlags = CellFlags(1 << 5);
    pub const HIDDEN: CellFlags = CellFlags(1 << 6);
    /// First cell of a double-width character.
    pub const WIDE: CellFlags = CellFlags(1 << 7);
    /// Second cell of a double-width character (`ch` is a space).
    pub const WIDE_SPACER: CellFlags = CellFlags(1 << 8);

    /// True when every bit of `f` is set.
    #[must_use]
    pub fn contains(self, f: CellFlags) -> bool {
        self.0 & f.0 == f.0
    }
}

impl BitOr for CellFlags {
    type Output = CellFlags;
    fn bitor(self, rhs: CellFlags) -> CellFlags {
        CellFlags(self.0 | rhs.0)
    }
}

/// One visible cell with resolved colours (inverse already applied).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderCell {
    pub ch: char,
    pub fg: Rgb,
    pub bg: Rgb,
    pub flags: CellFlags,
}

/// Cursor shape requested by the application (DECSCUSR).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Underline,
    Beam,
}

/// Visible cursor, zero-based within the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderCursor {
    pub row: u16,
    pub col: u16,
    pub shape: CursorShape,
}

/// Snapshot of the visible screen.
#[derive(Debug, Clone, Default)]
pub struct RenderFrame {
    pub cols: u16,
    pub rows: u16,
    /// Row-major, `cols * rows` entries.
    pub cells: Vec<RenderCell>,
    /// `None` when hidden (DECTCEM) or when the view is scrolled into the history.
    pub cursor: Option<RenderCursor>,
}

impl RenderFrame {
    /// Row `r` of the frame (`cols` cells); empty when out of range.
    #[must_use]
    pub fn row(&self, r: u16) -> &[RenderCell] {
        let cols = usize::from(self.cols);
        let start = usize::from(r) * cols;
        self.cells.get(start..start + cols).unwrap_or(&[])
    }
}

fn rgb((r, g, b): (u8, u8, u8)) -> Rgb {
    Rgb { r, g, b }
}

impl Terminal {
    /// Copy the visible screen into `out`, reusing the capacity of `out.cells`.
    pub fn render_into(&self, out: &mut RenderFrame) {
        let term = self.engine();
        let grid = term.grid();
        let colors = term.colors();
        let resolve = |c: Color| -> Rgb {
            let idx = match c {
                Color::Spec(c) => {
                    return Rgb {
                        r: c.r,
                        g: c.g,
                        b: c.b,
                    };
                }
                Color::Indexed(i) => usize::from(i),
                Color::Named(NamedColor::Foreground | NamedColor::BrightForeground) => 256,
                Color::Named(NamedColor::Background) => 257,
                Color::Named(NamedColor::Cursor) => 258,
                Color::Named(n) => n as usize,
            };
            (idx < COLOR_COUNT)
                .then(|| colors[idx])
                .flatten()
                .map_or_else(
                    || rgb(palette::default_color(idx)),
                    |c| Rgb {
                        r: c.r,
                        g: c.g,
                        b: c.b,
                    },
                )
        };
        let rows = grid.screen_lines();
        let cols = grid.columns();
        let offset = grid.display_offset();
        out.cells.clear();
        out.cells.reserve(rows * cols);
        out.cols = u16::try_from(cols).unwrap_or(u16::MAX);
        out.rows = u16::try_from(rows).unwrap_or(u16::MAX);
        for line in 0..rows {
            let r = i32::try_from(line)
                .unwrap_or(i32::MAX)
                .saturating_sub(i32::try_from(offset).unwrap_or(i32::MAX));
            for col in 0..cols {
                let cell = &grid[Line(r)][Column(col)];
                let f = cell.flags;
                let (mut fg, mut bg) = (resolve(cell.fg), resolve(cell.bg));
                let mut flags = CellFlags::default();
                for (engine, ours) in [
                    (Flags::BOLD, CellFlags::BOLD),
                    (Flags::ITALIC, CellFlags::ITALIC),
                    (Flags::DIM, CellFlags::DIM),
                    (Flags::STRIKEOUT, CellFlags::STRIKEOUT),
                    (Flags::WIDE_CHAR, CellFlags::WIDE),
                    (Flags::HIDDEN, CellFlags::HIDDEN),
                ] {
                    if f.contains(engine) {
                        flags = flags | ours;
                    }
                }
                if f.intersects(Flags::ALL_UNDERLINES) {
                    flags = flags | CellFlags::UNDERLINE;
                }
                if f.contains(Flags::INVERSE) {
                    flags = flags | CellFlags::INVERSE;
                    std::mem::swap(&mut fg, &mut bg);
                }
                let spacer =
                    f.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
                if spacer {
                    flags = flags | CellFlags::WIDE_SPACER;
                }
                let ch = if spacer || cell.c == '\t' {
                    ' '
                } else {
                    cell.c
                };
                out.cells.push(RenderCell { ch, fg, bg, flags });
            }
        }
        let shape = match term.cursor_style().shape {
            EngineShape::Underline => Some(CursorShape::Underline),
            EngineShape::Beam => Some(CursorShape::Beam),
            EngineShape::Block | EngineShape::HollowBlock => Some(CursorShape::Block),
            EngineShape::Hidden => None,
        };
        let pos = self.cursor();
        out.cursor = if term.mode().contains(TermMode::SHOW_CURSOR) && offset == 0 {
            shape.map(|shape| RenderCursor {
                row: pos.row,
                col: pos.col,
                shape,
            })
        } else {
            None
        };
    }
}
