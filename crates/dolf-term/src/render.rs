//! Read API for the renderer: copies the visible screen into a reusable [`RenderFrame`] with
//! colours already resolved (palette plus OSC 4/10/11 overrides, inverse applied).
use crate::palette;
use crate::terminal::Terminal;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::color::{COUNT as COLOR_COUNT, Colors};
use alacritty_terminal::vte::ansi::{Color, CursorShape as EngineShape, NamedColor};
use std::ops::BitOr;

/// 24-bit colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    /// The colour at 2/3 intensity (each channel rounded): how dim text (SGR 2, `CellFlags::DIM`)
    /// and the named `Dim*` colours are drawn.
    #[must_use]
    pub fn dimmed(self) -> Rgb {
        let dim = |v: u8| u8::try_from((u16::from(v) * 2 + 1) / 3).unwrap_or(u8::MAX);
        Rgb {
            r: dim(self.r),
            g: dim(self.g),
            b: dim(self.b),
        }
    }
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
    /// The cell is part of the selection; colours are left untouched.
    pub const SELECTED: CellFlags = CellFlags(1 << 9);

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

/// Resolves an engine colour: OSC 4/10/11 overrides first, then the default palette.
///
/// The named `Dim*` colours are the dimmed (`Rgb::dimmed`) base colour, `DimForeground` the
/// dimmed foreground, each following the overrides of its base colour unless the dim colour
/// itself is overridden. (The engine never stores them in cells, SGR 2 only sets the DIM flag,
/// but the mapping must not fall back to the foreground if one appears.)
pub(crate) fn resolve_color(colors: &Colors, c: Color) -> Rgb {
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
    if let Some(c) = (idx < COLOR_COUNT).then(|| colors[idx]).flatten() {
        return Rgb {
            r: c.r,
            g: c.g,
            b: c.b,
        };
    }
    match c {
        Color::Named(NamedColor::DimForeground) => {
            resolve_color(colors, Color::Named(NamedColor::Foreground)).dimmed()
        }
        // `to_bright` maps DimBlack..DimWhite to Black..White.
        Color::Named(
            n @ (NamedColor::DimBlack
            | NamedColor::DimRed
            | NamedColor::DimGreen
            | NamedColor::DimYellow
            | NamedColor::DimBlue
            | NamedColor::DimMagenta
            | NamedColor::DimCyan
            | NamedColor::DimWhite),
        ) => resolve_color(colors, Color::Named(n.to_bright())).dimmed(),
        _ => rgb(palette::default_color(idx)),
    }
}

impl Terminal {
    /// Copy the visible screen into `out`, reusing the capacity of `out.cells`.
    pub fn render_into(&self, out: &mut RenderFrame) {
        let term = self.engine();
        let grid = term.grid();
        let colors = term.colors();
        let resolve = |c: Color| resolve_color(colors, c);
        // Resolve the common style once per snapshot, including OSC 10/11 changes.
        let foreground = resolve(Color::Named(NamedColor::Foreground));
        let background = resolve(Color::Named(NamedColor::Background));
        let rows = grid.screen_lines();
        let cols = grid.columns();
        let offset = grid.display_offset();
        let selected = crate::history::selected(term);
        out.cells.clear();
        out.cells.reserve(rows * cols);
        out.cols = u16::try_from(cols).unwrap_or(u16::MAX);
        out.rows = u16::try_from(rows).unwrap_or(u16::MAX);
        for line in 0..rows {
            let r = i32::try_from(line)
                .unwrap_or(i32::MAX)
                .saturating_sub(i32::try_from(offset).unwrap_or(i32::MAX));
            for (col, cell) in grid[Line(r)][..].iter().enumerate() {
                let f = cell.flags;
                if selected.is_none()
                    && f.is_empty()
                    && cell.fg == Color::Named(NamedColor::Foreground)
                    && cell.bg == Color::Named(NamedColor::Background)
                {
                    out.cells.push(RenderCell {
                        ch: if cell.c == '\t' { ' ' } else { cell.c },
                        fg: foreground,
                        bg: background,
                        flags: CellFlags::default(),
                    });
                    continue;
                }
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
                // A wide character and its spacer are one glyph: they share the flag.
                let partner = if f.contains(Flags::WIDE_CHAR) {
                    Some(Point::new(Line(r), Column(col + 1)))
                } else if f.contains(Flags::WIDE_CHAR_SPACER) && col > 0 {
                    Some(Point::new(Line(r), Column(col - 1)))
                } else if f.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
                    Some(Point::new(Line(r + 1), Column(0)))
                } else {
                    None
                };
                if selected.as_ref().is_some_and(|range| {
                    range.contains(Point::new(Line(r), Column(col)))
                        || partner.is_some_and(|p| range.contains(p))
                }) {
                    flags = flags | CellFlags::SELECTED;
                }
                out.cells.push(RenderCell { ch, fg, bg, flags });
            }
        }
        debug_assert_eq!(out.cells.len(), cols * rows);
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

#[cfg(test)]
mod tests {
    use super::{Rgb, resolve_color};
    use alacritty_terminal::term::color::Colors;
    use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb as EngineRgb};

    #[test]
    fn named_dim_colours_are_the_dimmed_base_colours() {
        let colors = Colors::default();
        let red = Rgb {
            r: 0xf8,
            g: 0x71,
            b: 0x71,
        };
        assert_eq!(
            resolve_color(&colors, Color::Named(NamedColor::DimRed)),
            red.dimmed()
        );
        assert_eq!(
            resolve_color(&colors, Color::Named(NamedColor::DimBlack)),
            Rgb {
                r: 0x92,
                g: 0x92,
                b: 0x95
            }
            .dimmed()
        );
        let white = Rgb {
            r: 0xe5,
            g: 0xe5,
            b: 0xe5,
        };
        assert_eq!(
            resolve_color(&colors, Color::Named(NamedColor::DimWhite)),
            white.dimmed()
        );
        assert_eq!(
            resolve_color(&colors, Color::Named(NamedColor::DimForeground)),
            white.dimmed()
        );
    }

    #[test]
    fn named_dim_colours_follow_palette_overrides() {
        let mut colors = Colors::default();
        colors[NamedColor::Blue] = Some(EngineRgb {
            r: 30,
            g: 60,
            b: 90,
        });
        colors[NamedColor::Foreground] = Some(EngineRgb {
            r: 90,
            g: 90,
            b: 90,
        });
        assert_eq!(
            resolve_color(&colors, Color::Named(NamedColor::DimBlue)),
            Rgb {
                r: 20,
                g: 40,
                b: 60
            }
        );
        assert_eq!(
            resolve_color(&colors, Color::Named(NamedColor::DimForeground)),
            Rgb {
                r: 60,
                g: 60,
                b: 60
            }
        );
    }
}
