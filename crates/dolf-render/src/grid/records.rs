//! The instance records of a frame: one per cell, as the shader reads them.

use dolf_term::{CellFlags, CursorShape, RenderCell, RenderFrame, Rgb};

use super::{BACKGROUND, CURSOR_COLOR, GridRenderer, SELECTION_BG};
use crate::RenderError;
use crate::atlas::{AtlasSlot, GlyphKey};
use crate::boxdraw;
use crate::color_atlas::ColorAtlas;
use crate::gpu::Gpu;

/// Bytes per cell record (`shaders/grid.hlsl`, `CellRecord`).
pub(super) const RECORD_BYTES: u32 = 16;

// `pos_flags` bits (`shaders/grid.hlsl`).
const F_UNDERLINE: u32 = 1 << 24;

const F_STRIKE: u32 = 1 << 25;

const F_WIDE: u32 = 1 << 26;

const F_NO_GLYPH: u32 = 1 << 27;

const CURSOR_SHIFT: u32 = 28;

const F_COLOR: u32 = 1 << 30;

const CURSOR_OUTLINE: u32 = 1;

const CURSOR_UNDERLINE: u32 = 2;

const CURSOR_BEAM: u32 = 3;

/// One cell record: `glyph_xy`, `fg_rgba`, `bg_rgba`, `pos_flags`.
pub(super) type Record = [u32; 4];

/// A cursor ready for the records: on the left half of a wide character, inside the grid.
#[derive(Clone, Copy)]
struct Cursor {
    row: u32,
    col: u32,
    shape: CursorShape,
    wide: bool,
}

/// Places the cursor on a cell that has a record: a cursor on a `WIDE_SPACER` moves to the
/// left half of its wide character (`shaders/grid.hlsl`). `None` if it is outside the frame.
fn normalise_cursor(frame: &RenderFrame, row: u16, col: u16, shape: CursorShape) -> Option<Cursor> {
    if row >= frame.rows || col >= frame.cols {
        return None;
    }
    let cols = usize::from(frame.cols);
    let at = |c: u16| frame.cells.get(usize::from(row) * cols + usize::from(c));
    let mut col = col;
    if col > 0 && at(col).is_some_and(|c| c.flags.contains(CellFlags::WIDE_SPACER)) {
        col -= 1;
    }
    let wide = at(col).is_some_and(|c| c.flags.contains(CellFlags::WIDE));
    Some(Cursor {
        row: u32::from(row),
        col: u32::from(col),
        shape,
        wide,
    })
}

/// A cell index or coordinate below 4096 * 4096 as `u32`.
fn index_u32(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// `fg_rgba` / `bg_rgba`: R in bits 0..7, G 8..15, B 16..23, A = 0xFF.
fn pack(c: Rgb) -> u32 {
    u32::from(c.r) | (u32::from(c.g) << 8) | (u32::from(c.b) << 16) | (0xff << 24)
}

impl GridRenderer {
    /// Fills `self.records` for `frame` (and assigns atlas slots to its glyphs).
    pub(super) fn build_records(
        &mut self,
        gpu: &Gpu,
        frame: &RenderFrame,
        focused: bool,
    ) -> Result<(), RenderError> {
        self.records.clear();
        let cols = usize::from(frame.cols);
        if cols == 0 || frame.rows == 0 {
            return Ok(());
        }
        let total = cols * usize::from(frame.rows);
        let cells = &frame.cells[..total.min(frame.cells.len())];
        let cursor = frame
            .cursor
            .and_then(|c| normalise_cursor(frame, c.row, c.col, c.shape));

        self.atlas.begin_frame();
        if let Some(color) = &mut self.color {
            color.begin_frame();
        }
        self.records.reserve(total + 1);
        for (i, cell) in cells.iter().enumerate() {
            if cell.flags.contains(CellFlags::WIDE_SPACER) {
                continue;
            }
            // `i < total <= 4096 * 4096`, so both fit in 12 bits.
            let (row, col) = (index_u32(i / cols), index_u32(i % cols));
            let mut record = self.cell_record(gpu, cell, row, col)?;
            if let Some(c) = cursor
                && focused
                && c.shape == CursorShape::Block
                && (c.row, c.col) == (row, col)
            {
                record[1] = pack(BACKGROUND);
                record[2] = pack(CURSOR_COLOR);
            }
            self.records.push(record);
        }
        if let Some(c) = cursor {
            let kind = match c.shape {
                CursorShape::Block if focused => None,
                CursorShape::Block => Some(CURSOR_OUTLINE),
                CursorShape::Underline => Some(CURSOR_UNDERLINE),
                CursorShape::Beam => Some(CURSOR_BEAM),
            };
            if let Some(kind) = kind {
                let wide = if c.wide { F_WIDE } else { 0 };
                self.records.push([
                    0,
                    pack(CURSOR_COLOR),
                    0,
                    c.col | (c.row << 12) | wide | (kind << CURSOR_SHIFT),
                ]);
            }
        }
        Ok(())
    }

    /// The record of one (non-spacer) cell.
    fn cell_record(
        &mut self,
        gpu: &Gpu,
        cell: &RenderCell,
        row: u32,
        col: u32,
    ) -> Result<Record, RenderError> {
        let f = cell.flags;
        let wide = f.contains(CellFlags::WIDE);
        let mut pos = col | (row << 12);
        if f.contains(CellFlags::UNDERLINE) {
            pos |= F_UNDERLINE;
        }
        if f.contains(CellFlags::STRIKEOUT) {
            pos |= F_STRIKE;
        }
        if wide {
            pos |= F_WIDE;
        }
        let mut glyph_xy = 0;
        if cell.ch == ' ' || cell.ch == '\0' || f.contains(CellFlags::HIDDEN) {
            pos |= F_NO_GLYPH;
        } else {
            let key = GlyphKey {
                ch: cell.ch,
                bold: f.contains(CellFlags::BOLD),
                italic: f.contains(CellFlags::ITALIC),
                wide,
            };
            match self.glyph_slot(gpu, key) {
                Ok((slot, colour)) => {
                    glyph_xy = u32::from(slot.x) | (u32::from(slot.y) << 16);
                    if colour {
                        pos |= F_COLOR;
                    }
                }
                // No slot this frame: draw the cell without its glyph.
                Err(RenderError::AtlasFull) => pos |= F_NO_GLYPH,
                Err(err) => return Err(err),
            }
        }
        let fg = if f.contains(CellFlags::DIM) {
            cell.fg.dimmed()
        } else {
            cell.fg
        };
        // A selected wide cell is drawn from its left half, which spans both columns.
        let bg = if f.contains(CellFlags::SELECTED) {
            SELECTION_BG
        } else {
            cell.bg
        };
        Ok([glyph_xy, pack(fg), pack(bg), pos])
    }

    /// The atlas slot of `key` and whether it is in the colour atlas. Glyphs already in either
    /// atlas keep their place; a new glyph is classified once and inserted into the colour atlas
    /// (created here on first use) or the grayscale one. Box drawing and block elements are
    /// drawn by hand into the grayscale atlas (`boxdraw`), so they are never classified.
    fn glyph_slot(&mut self, gpu: &Gpu, key: GlyphKey) -> Result<(AtlasSlot, bool), RenderError> {
        if boxdraw::is_box_glyph(key.ch) {
            // Hand-drawn shapes ignore bold and italic: one tile per character and width.
            let key = GlyphKey {
                bold: false,
                italic: false,
                ..key
            };
            return self.atlas.get_or_insert(key).map(|slot| (slot, false));
        }
        if let Some(slot) = self.color.as_mut().and_then(|c| c.lookup(key)) {
            return Ok((slot, true));
        }
        if let Some(slot) = self.atlas.lookup(key) {
            return Ok((slot, false));
        }
        if self.classifier.is_colour(&self.text, &self.font, key) {
            let color = match &mut self.color {
                Some(color) => color,
                None => self
                    .color
                    .insert(ColorAtlas::new(&self.text, gpu, &self.font)?),
            };
            return color.get_or_insert(key).map(|slot| (slot, true));
        }
        self.atlas.get_or_insert(key).map(|slot| (slot, false))
    }
}
