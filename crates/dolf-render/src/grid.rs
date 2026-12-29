//! The terminal grid renderer: one instanced quad per painted cell, glyphs sampled from the atlas.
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

mod buffers;
mod records;

use std::fmt;

use dolf_term::{RenderFrame, Rgb};
use windows::Win32::Foundation::{E_POINTER, RECT};
use windows::Win32::Graphics::Direct3D::D3D11_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE,
    D3D11_FILL_SOLID, D3D11_RASTERIZER_DESC, D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT, ID3D11Buffer,
    ID3D11Device, ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView,
    ID3D11VertexShader,
};

use crate::atlas::GlyphAtlas;
use crate::color_atlas::{ColorAtlas, ColorClassifier};
use crate::gpu::{Gpu, hresult_bits, map_err};
use crate::target::{RenderTarget, clear_color, ensure_same_device, flag_bits, invalid_arg};
use crate::text::{CellMetrics, FontSpec, TextSystem};
use crate::{GRID_PS, GRID_VS, RenderError};
use buffers::{CONSTANTS_BYTES, CellBuffer, write_discard};
use records::Record;

/// Cursor colour of the spec; the character under a focused block cursor is drawn in black.
const CURSOR_COLOR: Rgb = Rgb {
    r: 0xed,
    g: 0xed,
    b: 0xed,
};

/// Background of a selected cell; its text keeps its own colour.
pub const SELECTION_BG: Rgb = Rgb {
    r: 0x28,
    g: 0x28,
    b: 0x2a,
};

/// Background the target is cleared to.
const BACKGROUND: Rgb = Rgb { r: 0, g: 0, b: 0 };

/// Largest column / row the 12-bit fields of a record can hold, plus one.
const MAX_GRID_DIM: u16 = 4096;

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

/// Expand the bounds of earlier clips and report whether this clip is still clear.
/// Overestimating the bounds only draws extra backgrounds in gaps between panes.
fn include_clip(painted: &mut Option<RECT>, clip: RECT) -> bool {
    let Some(bounds) = painted else {
        *painted = Some(clip);
        return true;
    };
    let separate = clip.left >= bounds.right
        || clip.right <= bounds.left
        || clip.top >= bounds.bottom
        || clip.bottom <= bounds.top;
    bounds.left = bounds.left.min(clip.left);
    bounds.top = bounds.top.min(clip.top);
    bounds.right = bounds.right.max(clip.right);
    bounds.bottom = bounds.bottom.max(clip.bottom);
    separate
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
        let mut painted = None;
        let result = panes.iter().try_for_each(|pane| {
            let Some(scissor) = pane.clip_px.scissor(size) else {
                return Ok(());
            };
            let cleared = include_clip(&mut painted, scissor);
            self.draw_pane(gpu, &rtv, size, pane, scissor, cleared)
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
        cleared: bool,
    ) -> Result<(), RenderError> {
        let (frame, origin_px) = (pane.frame, pane.origin_px);
        self.build_records(gpu, frame, pane.focused, cleared)?;
        if self.records.is_empty() {
            return Ok(());
        }
        self.atlas.flush(gpu)?;
        if let Some(color) = &mut self.color {
            color.flush(gpu)?;
        }
        let cells_view = self.upload_records(gpu)?;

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

#[cfg(test)]
mod tests;
