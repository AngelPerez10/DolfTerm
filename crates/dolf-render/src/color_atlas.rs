//! Colour glyph atlas: a premultiplied BGRA texture of colour emoji, created lazily, with the
//! same least-recently-used eviction as the grayscale `GlyphAtlas`.
//!
//! Contract with the grid shader (`shaders/grid.hlsl`, `color_atlas`): the texture is
//! `DXGI_FORMAT_B8G8R8A8_UNORM` with premultiplied alpha, slots are addressed in cells (atlas
//! pixel = slot * cell size), and a wide glyph occupies two adjacent cells of the same row.
//!
//! The renderer creates the atlas only when the first colour glyph of a frame appears, so a
//! terminal that never shows emoji never pays for it.
//!
//! Colour glyphs come from `COLOR_FONT_FAMILY` (Segoe UI Emoji). `ColorClassifier` decides which
//! characters are colour glyphs with `IDWriteFactory4::TranslateColorGlyphRun`; `flush` draws the
//! layers it returns: COLR v0 layers and outlines with `DrawGlyphRun` in their palette colour,
//! bitmap formats (PNG, JPEG, TIFF, premultiplied BGRA) with `DrawColorBitmapGlyphRun`. The SVG
//! and `COLRv1` paint-tree formats are never requested: Segoe UI Emoji also carries COLR v0 layers,
//! and the GPU SVG path of Direct2D kept memory resident (phase 3.1).
//!
//! Rasterisation is the same as in `GlyphAtlas`: on the Direct2D device of the `Gpu` (shared with
//! the glyph atlas and the UI), the device context and target live for one `flush`, then
//! `ClearResources(0)` (see `GlyphAtlas` for why that is kept on a shared device).
#![cfg_attr(
    not(feature = "test-support"),
    allow(
        unreachable_pub,
        dead_code,
        reason = "`pub` only for the integration tests (feature `test-support`); otherwise \
                  crate-private and consumed by the grid renderer"
    )
)]

mod classifier;
mod glyph_run;
mod raster;

use crate::RenderError;
use crate::atlas::{AtlasSlot, GlyphKey, Packer, create_texture, create_view, layout, whole_px};
use crate::gpu::{Gpu, map_d2d_error, map_err};
use crate::target::{ensure_same_device, invalid_arg};
use crate::text::{CellMetrics, FontSpec, TextSystem};
pub(crate) use classifier::ColorClassifier;
use classifier::color_face;
use std::fmt;
use windows::Win32::Graphics::Direct2D::ID2D1Device;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_METRICS, IDWriteFactory4, IDWriteFontFace,
};
use windows::core::Interface;

/// Capacity of the colour atlas, in double cells (one wide glyph each; a narrow colour glyph
/// takes half of one). About 0.3 MiB at 96 DPI.
pub const COLOR_ATLAS_CELLS: usize = 256;

/// The colour atlas of one font size, on the `Gpu` it was created with.
pub struct ColorAtlas {
    device: ID3D11Device,
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    d2d: ID2D1Device,
    factory: IDWriteFactory4,
    face: IDWriteFontFace,
    face_metrics: DWRITE_FONT_METRICS,
    metrics: CellMetrics,
    /// Em size of the terminal font, the largest colour glyphs are drawn at.
    em_px: f32,
    width_px: u32,
    height_px: u32,
    packer: Packer,
    /// Glyphs with a slot but not rasterised yet.
    pending: Vec<(GlyphKey, u32)>,
}

impl fmt::Debug for ColorAtlas {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ColorAtlas")
            .field("width_px", &self.width_px)
            .field("height_px", &self.height_px)
            .field("len", &self.packer.len())
            .finish_non_exhaustive()
    }
}

impl ColorAtlas {
    /// Creates the colour atlas (`COLOR_ATLAS_CELLS` double cells) for the cells of `font`.
    ///
    /// # Errors
    /// `RenderError::FontUnavailable` if neither family of `font` or `COLOR_FONT_FAMILY` is
    /// installed; `RenderError::DeviceLost` or `RenderError::Hresult` if a Direct3D, Direct2D or
    /// DirectWrite call fails.
    pub fn new(text: &TextSystem, gpu: &Gpu, font: &FontSpec) -> Result<ColorAtlas, RenderError> {
        let metrics = text.cell_metrics(font)?;
        let face = color_face(text)?.ok_or(RenderError::FontUnavailable)?;
        let factory: IDWriteFactory4 = text.factory().cast().map_err(map_err)?;
        let mut face_metrics = DWRITE_FONT_METRICS::default();
        // SAFETY: the out-pointer refers to a live local.
        unsafe { face.GetMetrics(&raw mut face_metrics) };

        let (cell_w, cell_h) = (whole_px(metrics.width_px), whole_px(metrics.height_px));
        let pairs = u32::try_from(COLOR_ATLAS_CELLS).map_err(|_| invalid_arg())?;
        // Lay out double cells, so every row has an even number of cells and no cell is lost
        // to a wide glyph that does not fit at the end of a row.
        let (pair_cols, rows) = layout(pairs, 2 * cell_w, cell_h).ok_or_else(invalid_arg)?;
        let cols = 2 * pair_cols;
        let (width_px, height_px) = (cols * cell_w, rows * cell_h);

        let texture = create_texture(gpu, width_px, height_px)?;
        let srv = create_view(gpu, &texture)?;
        let d2d = gpu.d2d()?;
        tracing::debug!(
            width_px,
            height_px,
            bytes = u64::from(width_px) * u64::from(height_px) * 4,
            "colour glyph atlas created"
        );
        Ok(ColorAtlas {
            device: gpu.device().clone(),
            texture,
            srv,
            d2d,
            factory,
            face,
            face_metrics,
            metrics,
            em_px: font.size_px,
            width_px,
            height_px,
            packer: Packer::new(2 * pairs, cols),
            pending: Vec::new(),
        })
    }

    /// The atlas key of `key`: colour glyphs have no bold or italic variant.
    fn normalise(key: GlyphKey) -> GlyphKey {
        GlyphKey {
            bold: false,
            italic: false,
            ..key
        }
    }

    /// The slot of `key`, assigning one (and queuing the glyph for `flush`) on first use, with
    /// the eviction rules of `GlyphAtlas::get_or_insert`.
    ///
    /// # Errors
    /// `RenderError::AtlasFull` if every candidate slot holds a glyph used in the current frame.
    pub fn get_or_insert(&mut self, key: GlyphKey) -> Result<AtlasSlot, RenderError> {
        let key = Self::normalise(key);
        if let Some(slot) = self.lookup(key) {
            return Ok(slot);
        }
        let cell = self.packer.insert(key).ok_or(RenderError::AtlasFull)?;
        self.pending.push((key, cell));
        Ok(self.packer.slot(cell, key.wide))
    }

    /// The slot of `key` if it is already in the atlas (marking it as used in the current
    /// frame); never inserts.
    pub(crate) fn lookup(&mut self, key: GlyphKey) -> Option<AtlasSlot> {
        let key = Self::normalise(key);
        self.packer
            .touch(key)
            .map(|cell| self.packer.slot(cell, key.wide))
    }

    /// Starts a new frame: glyphs used from now on are more recent than every earlier one.
    pub fn begin_frame(&mut self) {
        self.packer.frame += 1;
    }

    /// Number of glyphs in the atlas.
    #[must_use]
    pub fn len(&self) -> usize {
        self.packer.len()
    }

    /// Whether the atlas holds no glyph.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.packer.len() == 0
    }

    /// Capacity in double cells (`COLOR_ATLAS_CELLS`).
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.packer.capacity as usize / 2
    }

    /// Size of one atlas cell in pixels.
    #[must_use]
    pub fn cell_px(&self) -> (u32, u32) {
        (
            whole_px(self.metrics.width_px),
            whole_px(self.metrics.height_px),
        )
    }

    /// Size of the atlas texture in pixels.
    #[must_use]
    pub fn size_px(&self) -> (u32, u32) {
        (self.width_px, self.height_px)
    }

    /// Rasterises every glyph queued by `get_or_insert` since the last successful flush, each
    /// centred in its slot on a transparent background.
    ///
    /// # Errors
    /// As `GlyphAtlas::flush`.
    pub fn flush(&mut self, gpu: &Gpu) -> Result<(), RenderError> {
        ensure_same_device(&self.device, gpu)?;
        if self.pending.is_empty() {
            return Ok(());
        }
        let result = self.rasterise_pending();
        // SAFETY: releases Direct2D's cached resources; no drawing is in progress (every user
        // of the shared device draws on this thread, between its own BeginDraw and EndDraw).
        unsafe { self.d2d.ClearResources(0) };
        result.map_err(|err| map_d2d_error(&err, "colour glyph rasterisation"))?;
        self.pending.clear();
        Ok(())
    }

    /// The shader resource view of the atlas texture, for `gpu`.
    ///
    /// # Errors
    /// `RenderError::Hresult(E_INVALIDARG)` if `gpu` is not the device that created the atlas.
    pub(crate) fn shader_view(&self, gpu: &Gpu) -> Result<&ID3D11ShaderResourceView, RenderError> {
        ensure_same_device(&self.device, gpu)?;
        Ok(&self.srv)
    }

    /// Copies the atlas texture back to the CPU (see `Offscreen::read_rgba` for the layout;
    /// the colours stay premultiplied).
    ///
    /// # Errors
    /// `RenderError::Hresult(E_INVALIDARG)` if `gpu` is not the device that created the atlas;
    /// `RenderError::DeviceLost` or `RenderError::Hresult` if the copy fails.
    #[cfg(feature = "test-support")]
    pub fn read_rgba(&self, gpu: &Gpu) -> Result<Vec<u8>, RenderError> {
        ensure_same_device(&self.device, gpu)?;
        crate::target::read_texture_rgba(gpu, &self.texture, self.width_px, self.height_px)
    }
}

#[cfg(test)]
mod tests;
