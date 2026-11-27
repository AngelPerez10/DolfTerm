//! The terminal grid renderer: one instanced quad per cell, glyphs sampled from the atlas.
//!
//! Colour glyphs (emoji) come from a second, colour atlas that is created only when the first
//! colour glyph is drawn (`color_atlas.rs`).
//!
//! Implements the CPU side of the contract in `shaders/grid.hlsl` (cell records, constants,
//! cursor overlay, pipeline state). Each `draw_panes` clears the target to `#000000` once and,
//! for every pane, rebuilds the cell records of its frame, rasterises the glyphs it has not seen
//! yet into the atlas, uploads the records with `Map(WRITE_DISCARD)` and issues a single
//! `DrawInstanced` call clipped to the pane by a scissor rectangle. `draw` is one pane that
//! covers the whole target.
//!
//! Dim text (`CellFlags::DIM`) is resolved on upload: its foreground is `Rgb::dimmed` (2/3
//! intensity, the same factor `dolf-term` uses for the named `Dim*` colours).

use std::fmt;

use dolf_term::{CellFlags, CursorShape, RenderCell, RenderFrame, Rgb};
use windows::Win32::Foundation::{E_POINTER, RECT};
use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC,
    D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE, D3D11_FILL_SOLID, D3D11_MAP_WRITE_DISCARD,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED,
    D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT, ID3D11Buffer, ID3D11Device, ID3D11PixelShader,
    ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11ShaderResourceView, ID3D11VertexShader,
};

use crate::atlas::{AtlasSlot, GlyphAtlas, GlyphKey};
use crate::boxdraw;
use crate::color_atlas::{ColorAtlas, ColorClassifier};
use crate::gpu::{Gpu, hresult_bits, map_err};
use crate::target::{RenderTarget, clear_color, ensure_same_device, flag_bits, invalid_arg};
use crate::text::{CellMetrics, FontSpec, TextSystem};
use crate::{GRID_PS, GRID_VS, RenderError};

/// Cursor colour of the spec; the character under a focused block cursor is drawn in black.
const CURSOR_COLOR: Rgb = Rgb {
    r: 0xed,
    g: 0xed,
    b: 0xed,
};
/// Background of a selected cell; its text keeps its own colour.
pub const SELECTION_BG: Rgb = Rgb {
    r: 0x26,
    g: 0x4f,
    b: 0x78,
};
/// Background the target is cleared to.
const BACKGROUND: Rgb = Rgb { r: 0, g: 0, b: 0 };

/// Bytes per cell record (`shaders/grid.hlsl`, `CellRecord`).
const RECORD_BYTES: u32 = 16;
/// Size of the `GridConstants` buffer (`shaders/grid.hlsl`): four `float4`.
const CONSTANTS_BYTES: u32 = 64;
/// Largest column / row the 12-bit fields of a record can hold, plus one.
const MAX_GRID_DIM: u16 = 4096;
/// Smallest cell buffer allocated, in records.
const MIN_RECORDS: usize = 256;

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
type Record = [u32; 4];

/// A rectangle in physical pixels of a render target; it contains `x..x + w` by `y..y + h`.
///
/// It has the same fields and meaning as `dolf_window::RectPx` (and the pane rectangles of
/// `dolf-ui`): `dolf-render` depends on neither crate, so the caller converts field by field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RectPx {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width; zero or negative is empty.
    pub w: i32,
    /// Height; zero or negative is empty.
    pub h: i32,
}

impl RectPx {
    /// Whether `p` lies inside (the right and bottom edges are outside). An empty or negative
    /// size contains nothing.
    #[must_use]
    pub fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x
            && y >= self.y
            && i64::from(x) < i64::from(self.x) + i64::from(self.w)
            && i64::from(y) < i64::from(self.y) + i64::from(self.h)
    }

    /// The part of the rectangle inside a target of `width` x `height` pixels, as a scissor
    /// rectangle; `None` if that part is empty.
    fn scissor(&self, (width, height): (u32, u32)) -> Option<RECT> {
        let clamp = |v: i64, max: u32| i32::try_from(v.clamp(0, i64::from(max))).ok();
        let left = clamp(i64::from(self.x), width)?;
        let top = clamp(i64::from(self.y), height)?;
        let right = clamp(i64::from(self.x) + i64::from(self.w), width)?;
        let bottom = clamp(i64::from(self.y) + i64::from(self.h), height)?;
        (left < right && top < bottom).then_some(RECT {
            left,
            top,
            right,
            bottom,
        })
    }
}

/// One pane of `GridRenderer::draw_panes`.
#[derive(Debug, Clone, Copy)]
pub struct PaneDraw<'a> {
    /// The frame of the pane's terminal.
    pub frame: &'a RenderFrame,
    /// Where cell (0, 0) goes, in target pixels (snapped to whole pixels).
    pub origin_px: (f32, f32),
    /// The pane's rectangle: nothing of the pane is drawn outside it.
    pub clip_px: RectPx,
    /// Whether the pane has the keyboard focus (block cursor) or not (hollow cursor).
    pub focused: bool,
}

/// The structured buffer of cell records and its view.
struct CellBuffer {
    buffer: ID3D11Buffer,
    view: ID3D11ShaderResourceView,
    capacity: usize,
}

impl CellBuffer {
    /// The buffer's size in bytes (`ByteWidth`).
    fn bytes(&self) -> usize {
        self.capacity * RECORD_BYTES as usize
    }
}

/// Draws `RenderFrame`s with one font, on the `Gpu` it was created with.
pub struct GridRenderer {
    /// The device that owns every resource; `draw` and `set_font` check the caller's `Gpu`.
    device: ID3D11Device,
    vs: ID3D11VertexShader,
    ps: ID3D11PixelShader,
    raster: ID3D11RasterizerState,
    constants: ID3D11Buffer,
    cells: Option<CellBuffer>,
    atlas: GlyphAtlas,
    /// The colour atlas, created with the first colour glyph.
    color: Option<ColorAtlas>,
    /// Which glyphs go to the colour atlas.
    classifier: ColorClassifier,
    /// The text system the atlases were built with.
    text: TextSystem,
    /// Atlas capacity in cells; `None` is the atlas default.
    atlas_cells: Option<usize>,
    /// The font the atlas was built for.
    font: FontSpec,
    /// Records of the current frame, reused between frames.
    records: Vec<Record>,
}

impl fmt::Debug for GridRenderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GridRenderer")
            .field("atlas", &self.atlas)
            .field("color", &self.color)
            .field("cell_capacity", &self.cells.as_ref().map(|c| c.capacity))
            .finish_non_exhaustive()
    }
}

impl GridRenderer {
    /// Creates the shaders, pipeline state and glyph atlas for `font`.
    ///
    /// # Errors
    /// `RenderError::FontUnavailable` if neither family of `font` is installed;
    /// `RenderError::DeviceLost` or `RenderError::Hresult` if a graphics call fails.
    pub fn new(gpu: &Gpu, text: &TextSystem, font: FontSpec) -> Result<GridRenderer, RenderError> {
        Self::build(gpu, text, font, None)
    }

    /// As `new`, with an atlas of `cells` cells (tests of the full-atlas path).
    ///
    /// # Errors
    /// As `new`; `RenderError::Hresult(E_INVALIDARG)` if `cells` is 0.
    #[cfg(feature = "test-support")]
    pub fn with_atlas_capacity(
        gpu: &Gpu,
        text: &TextSystem,
        font: FontSpec,
        cells: usize,
    ) -> Result<GridRenderer, RenderError> {
        Self::build(gpu, text, font, Some(cells))
    }

    fn build(
        gpu: &Gpu,
        text: &TextSystem,
        font: FontSpec,
        atlas_cells: Option<usize>,
    ) -> Result<GridRenderer, RenderError> {
        gpu.check_device()?;
        let atlas = new_atlas(gpu, text, &font, atlas_cells)?;
        let device = gpu.device();
        let (mut vs, mut ps, mut raster, mut constants) = (None, None, None, None);
        let raster_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            // Required: the winding of the triangle strip is not part of the shader contract.
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: true.into(),
            // Every draw sets a scissor rectangle: the pane's clip (the whole target for `draw`).
            ScissorEnable: true.into(),
            ..Default::default()
        };
        let constants_desc = D3D11_BUFFER_DESC {
            ByteWidth: CONSTANTS_BYTES,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: flag_bits(D3D11_BIND_CONSTANT_BUFFER.0),
            CPUAccessFlags: flag_bits(D3D11_CPU_ACCESS_WRITE.0),
            MiscFlags: 0,
            StructureByteStride: 0,
        };
        // SAFETY: the shader blobs are complete DXBC containers compiled from grid.hlsl (checked
        // by `cargo xtask shaders --check`); the descriptors are fully initialised and every
        // out-pointer refers to a live local.
        unsafe {
            device
                .CreateVertexShader(GRID_VS, None, Some(&raw mut vs))
                .map_err(map_err)?;
            device
                .CreatePixelShader(GRID_PS, None, Some(&raw mut ps))
                .map_err(map_err)?;
            device
                .CreateRasterizerState(&raw const raster_desc, Some(&raw mut raster))
                .map_err(map_err)?;
            device
                .CreateBuffer(&raw const constants_desc, None, Some(&raw mut constants))
                .map_err(map_err)?;
        }
        let missing = || RenderError::Hresult(hresult_bits(E_POINTER));
        Ok(GridRenderer {
            device: device.clone(),
            vs: vs.ok_or_else(missing)?,
            ps: ps.ok_or_else(missing)?,
            raster: raster.ok_or_else(missing)?,
            constants: constants.ok_or_else(missing)?,
            cells: None,
            atlas,
            color: None,
            classifier: ColorClassifier::default(),
            text: text.clone(),
            atlas_cells,
            font,
            records: Vec::new(),
        })
    }

    /// Whether the colour atlas exists (it is created with the first colour glyph).
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn has_color_atlas(&self) -> bool {
        self.color.is_some()
    }

    /// The current font.
    #[must_use]
    pub fn font(&self) -> &FontSpec {
        &self.font
    }

    /// The pixel-snapped cell metrics of the current font.
    #[must_use]
    pub fn metrics(&self) -> CellMetrics {
        self.atlas.cell_metrics()
    }

    /// Switches to `font` (for example after a DPI change): recomputes the metrics and rebuilds
    /// the atlas. On failure the renderer keeps its previous font.
    ///
    /// # Errors
    /// `RenderError::Hresult(E_INVALIDARG)` if `gpu` is not the device of the renderer; as `new`
    /// otherwise.
    pub fn set_font(
        &mut self,
        gpu: &Gpu,
        text: &TextSystem,
        font: FontSpec,
    ) -> Result<(), RenderError> {
        gpu.check_device()?;
        ensure_same_device(&self.device, gpu)?;
        self.atlas = new_atlas(gpu, text, &font, self.atlas_cells)?;
        self.color = None;
        self.classifier = ColorClassifier::default();
        self.text = text.clone();
        self.font = font;
        Ok(())
    }

    /// Draws `frame` into `target` with cell (0, 0) at `origin_px` (snapped to whole pixels).
    ///
    /// The target is cleared to `#000000` first. A block cursor is drawn as an `#ededed` cell with
    /// the character in black when `focused`, as a 1 px outline otherwise; underline and beam
    /// cursors are bars. A glyph that does not fit in the atlas (`RenderError::AtlasFull`) is
    /// left out of its cell; the background and decorations are still drawn.
    ///
    /// # Errors
    /// `RenderError::DeviceLost` if the device is gone (the caller recreates the `Gpu`, the
    /// targets and the renderer); `RenderError::Hresult(E_INVALIDARG)` if `gpu` is not the device
    /// of the renderer or of `target`, if `target` has no view (a `Surface` after a failed
    /// resize), if the frame is wider or taller than 4096 cells or if `origin_px` is not finite;
    /// `RenderError::Hresult` if a graphics call fails.
    ///
    /// The same as `draw_panes` with one pane whose clip is the whole target.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        target: &dyn RenderTarget,
        frame: &RenderFrame,
        origin_px: (f32, f32),
        focused: bool,
    ) -> Result<(), RenderError> {
        let (width, height) = target.size_px();
        let pane = PaneDraw {
            frame,
            origin_px,
            clip_px: RectPx {
                x: 0,
                y: 0,
                w: i32::try_from(width).unwrap_or(i32::MAX),
                h: i32::try_from(height).unwrap_or(i32::MAX),
            },
            focused,
        };
        self.draw_panes(gpu, target, &[pane])
    }

    /// Clears `target` to `#000000` once and draws every pane of `panes`, in order, each with
    /// cell (0, 0) of its frame at its `origin_px` (snapped to whole pixels) and nothing outside
    /// its `clip_px` (a D3D11 scissor rectangle). A clip that is empty or lies outside the target
    /// draws nothing. Cursors and glyphs that do not fit in the atlas are drawn as in `draw`;
    /// the atlas starts a new frame for every pane, so each pane alone must fit in it.
    ///
    /// The scissor test is part of this renderer's rasteriser state; the rasteriser state and
    /// the scissor rectangles of the context are reset to their defaults afterwards, so the
    /// Direct2D UI drawn next on the same context is not clipped.
    ///
    /// # Errors
    /// As `draw`, for any pane. The panes are validated before the target is cleared, so an
    /// invalid pane leaves the target untouched; a graphics failure while drawing can leave it
    /// partly drawn.
    pub fn draw_panes(
        &mut self,
        gpu: &Gpu,
        target: &dyn RenderTarget,
        panes: &[PaneDraw<'_>],
    ) -> Result<(), RenderError> {
        gpu.check_device()?;
        ensure_same_device(&self.device, gpu)?;
        let rtv = target.render_view(gpu)?.clone();
        if panes.iter().any(|p| {
            p.frame.cols > MAX_GRID_DIM
                || p.frame.rows > MAX_GRID_DIM
                || !(p.origin_px.0.is_finite() && p.origin_px.1.is_finite())
        }) {
            return Err(invalid_arg());
        }
        let ctx = gpu.context();
        // SAFETY: the view belongs to this device (checked above); the colour outlives the call.
        unsafe { ctx.ClearRenderTargetView(&rtv, &clear_color(BACKGROUND)) };

        let size = target.size_px();
        let result = panes
            .iter()
            .try_for_each(|pane| match pane.clip_px.scissor(size) {
                Some(scissor) => self.draw_pane(gpu, &rtv, size, pane, scissor),
                None => Ok(()),
            });
        // SAFETY: resets the rasteriser state and the scissor rectangles of this device's
        // immediate context to their defaults (scissor test off); no resource is referenced.
        unsafe {
            ctx.RSSetState(None);
            ctx.RSSetScissorRects(None);
        }
        result
    }

    /// Draws one pane into `rtv` (a target of `width` x `height` pixels), clipped to `scissor`.
    fn draw_pane(
        &mut self,
        gpu: &Gpu,
        rtv: &ID3D11RenderTargetView,
        (width, height): (u32, u32),
        pane: &PaneDraw<'_>,
        scissor: RECT,
    ) -> Result<(), RenderError> {
        let (frame, origin_px) = (pane.frame, pane.origin_px);
        self.build_records(gpu, frame, pane.focused)?;
        if self.records.is_empty() {
            return Ok(());
        }
        self.atlas.flush(gpu)?;
        if let Some(color) = &mut self.color {
            color.flush(gpu)?;
        }
        let capacity = usize::from(frame.cols) * usize::from(frame.rows) + 1;
        let cells_view = self.upload_records(gpu, capacity)?;

        let constants = self.constants(origin_px, (width, height));
        write_discard(
            gpu,
            &self.constants,
            CONSTANTS_BYTES as usize,
            constants.as_flattened(),
        )?;

        let atlas_view = self.atlas.shader_view(gpu)?.clone();
        let color_view = match &self.color {
            Some(color) => Some(color.shader_view(gpu)?.clone()),
            None => None,
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "render target sizes are far below 2^24"
        )]
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: width as f32,
            Height: height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let count = u32::try_from(self.records.len()).map_err(|_| invalid_arg())?;
        let ctx = gpu.context();
        // SAFETY: every bound object belongs to this device (the renderer, the atlas and the
        // target were checked against `gpu`); the shaders read only the bound buffers, within
        // `count` records of a buffer that holds at least that many. The scissor rectangle lies
        // inside the target (`RectPx::scissor`). The views are unbound after the draw so the
        // atlas can be a Direct2D target again and the swap chain buffers can be resized.
        unsafe {
            ctx.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            ctx.OMSetBlendState(None, None, u32::MAX);
            ctx.OMSetDepthStencilState(None, 0);
            ctx.RSSetViewports(Some(&[viewport]));
            ctx.RSSetState(&self.raster);
            ctx.RSSetScissorRects(Some(&[scissor]));
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.VSSetShader(&self.vs, None);
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            ctx.VSSetShaderResources(0, Some(&[Some(cells_view.clone())]));
            ctx.PSSetShader(&self.ps, None);
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            ctx.PSSetShaderResources(0, Some(&[Some(cells_view), Some(atlas_view), color_view]));
            ctx.DrawInstanced(4, count, 0, 0);
            ctx.VSSetShaderResources(0, Some(&[None]));
            ctx.PSSetShaderResources(0, Some(&[None, None, None]));
            ctx.OMSetRenderTargets(None, None);
        }
        Ok(())
    }

    /// Fills `self.records` for `frame` (and assigns atlas slots to its glyphs).
    fn build_records(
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

    /// Uploads `self.records` into a buffer of at least `capacity` records (grown as needed).
    fn upload_records(
        &mut self,
        gpu: &Gpu,
        capacity: usize,
    ) -> Result<ID3D11ShaderResourceView, RenderError> {
        let needed = capacity.max(self.records.len());
        if self.cells.as_ref().is_none_or(|c| c.capacity < needed) {
            self.cells = None;
            self.cells = Some(create_cell_buffer(
                &self.device,
                needed.next_power_of_two().max(MIN_RECORDS),
            )?);
        }
        let cells = self.cells.as_ref().ok_or_else(invalid_arg)?;
        write_discard(
            gpu,
            &cells.buffer,
            cells.bytes(),
            self.records.as_flattened(),
        )?;
        Ok(cells.view.clone())
    }

    /// `GridConstants` (`shaders/grid.hlsl`); every position is a whole number of pixels.
    fn constants(&self, origin_px: (f32, f32), (width, height): (u32, u32)) -> [[f32; 4]; 4] {
        let m = self.metrics();
        let (atlas_w, atlas_h) = self.atlas.size_px();
        let (color_w, color_h) = self.color.as_ref().map_or((0, 0), ColorAtlas::size_px);
        #[expect(
            clippy::cast_precision_loss,
            reason = "target and atlas sizes are far below 2^24"
        )]
        [
            [
                m.width_px.round(),
                m.height_px.round(),
                origin_px.0.round(),
                origin_px.1.round(),
            ],
            [width as f32, height as f32, atlas_w as f32, atlas_h as f32],
            [
                m.underline_y_px.round(),
                m.underline_h_px.round(),
                m.strike_y_px.round(),
                0.0,
            ],
            [color_w as f32, color_h as f32, 0.0, 0.0],
        ]
    }
}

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

fn new_atlas(
    gpu: &Gpu,
    text: &TextSystem,
    font: &FontSpec,
    cells: Option<usize>,
) -> Result<GlyphAtlas, RenderError> {
    match cells {
        None => GlyphAtlas::new(text, gpu, font),
        Some(cells) => GlyphAtlas::with_capacity_cells(text, gpu, font, cells),
    }
}

/// A cell index or coordinate below 4096 * 4096 as `u32`.
fn index_u32(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// `fg_rgba` / `bg_rgba`: R in bits 0..7, G 8..15, B 16..23, A = 0xFF.
fn pack(c: Rgb) -> u32 {
    u32::from(c.r) | (u32::from(c.g) << 8) | (u32::from(c.b) << 16) | (0xff << 24)
}

fn create_cell_buffer(device: &ID3D11Device, records: usize) -> Result<CellBuffer, RenderError> {
    let bytes = u32::try_from(records)
        .ok()
        .and_then(|n| n.checked_mul(RECORD_BYTES))
        .ok_or_else(invalid_arg)?;
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: flag_bits(D3D11_BIND_SHADER_RESOURCE.0),
        CPUAccessFlags: flag_bits(D3D11_CPU_ACCESS_WRITE.0),
        MiscFlags: flag_bits(D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0),
        StructureByteStride: RECORD_BYTES,
    };
    let (mut buffer, mut view) = (None, None);
    // SAFETY: `desc` describes a dynamic structured buffer with no initial data; a null view
    // descriptor covers every element of it. The out-pointers refer to live locals.
    let buffer = unsafe {
        device
            .CreateBuffer(&raw const desc, None, Some(&raw mut buffer))
            .map_err(map_err)?;
        let buffer: ID3D11Buffer = buffer.ok_or(RenderError::Hresult(hresult_bits(E_POINTER)))?;
        device
            .CreateShaderResourceView(&buffer, None, Some(&raw mut view))
            .map_err(map_err)?;
        buffer
    };
    tracing::debug!(records, bytes, "grid cell buffer created");
    Ok(CellBuffer {
        buffer,
        view: view.ok_or(RenderError::Hresult(hresult_bits(E_POINTER)))?,
        capacity: records,
    })
}

/// Maps the dynamic buffer `buffer` of `capacity` bytes (its `ByteWidth`) with `WRITE_DISCARD`
/// and copies `data` to its start.
///
/// `T` is plain data without padding (`u32`, `f32`). Data larger than the buffer is a bug of
/// the caller: it asserts in debug builds and is refused with `E_INVALIDARG` otherwise, never
/// written past the mapping.
fn write_discard<T: Copy>(
    gpu: &Gpu,
    buffer: &ID3D11Buffer,
    capacity: usize,
    data: &[T],
) -> Result<(), RenderError> {
    let len = std::mem::size_of_val(data);
    debug_assert!(
        len <= capacity,
        "write_discard: {len} bytes into a buffer of {capacity}"
    );
    if len > capacity {
        return Err(invalid_arg());
    }
    let ctx = gpu.context();
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the buffer is DYNAMIC with CPU write access and belongs to this device, so a
    // WRITE_DISCARD mapping of subresource 0 is valid; while mapped, `pData` points to
    // `capacity >= size_of_val(data)` writable bytes (checked above; `capacity` is the
    // buffer's ByteWidth) that do not overlap `data`.
    unsafe {
        ctx.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&raw mut mapped))
            .map_err(map_err)?;
        std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), mapped.pData.cast::<u8>(), len);
        ctx.Unmap(buffer, 0);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GpuPreference;

    #[test]
    fn write_discard_fills_a_buffer_that_fits() {
        let gpu = Gpu::new(GpuPreference::Warp).unwrap();
        let cells = create_cell_buffer(gpu.device(), 2).unwrap();
        let records: [Record; 2] = [[1, 2, 3, 4], [5, 6, 7, 8]];
        write_discard(&gpu, &cells.buffer, cells.bytes(), records.as_flattened()).unwrap();
    }

    #[test]
    #[cfg_attr(debug_assertions, should_panic(expected = "write_discard"))]
    fn write_discard_refuses_data_larger_than_the_buffer() {
        let gpu = Gpu::new(GpuPreference::Warp).unwrap();
        let cells = create_cell_buffer(gpu.device(), 1).unwrap();
        let records: [Record; 2] = [[1, 2, 3, 4], [5, 6, 7, 8]];
        // Release builds report it instead of writing past the mapping.
        let result = write_discard(&gpu, &cells.buffer, cells.bytes(), records.as_flattened());
        assert!(matches!(result, Err(RenderError::Hresult(_))), "{result:?}");
    }
}
