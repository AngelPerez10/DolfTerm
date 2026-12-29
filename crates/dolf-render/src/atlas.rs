//! Glyph atlas: a BGRA texture of white-on-black grayscale coverage, packed in a grid of cells,
//! with least-recently-used eviction.
//!
//! Contract with the grid shader (`shaders/grid.hlsl`): the texture is
//! `DXGI_FORMAT_B8G8R8A8_UNORM` with r = g = b = coverage; slots are addressed in cells (atlas
//! pixel = slot * cell size); a wide glyph occupies two adjacent cells of the same row.
//!
//! Glyphs are rasterised lazily: `get_or_insert` assigns a slot and queues the glyph, `flush`
//! draws every queued glyph with one Direct2D `BeginDraw`/`EndDraw`. The renderer calls `flush`
//! after collecting the frame's glyphs and before sampling the atlas.
//!
//! Direct2D can keep device memory resident (glyph caches, text rendering resources). The atlas
//! keeps only the `ID2D1Device` (the one `Gpu::d2d` shares with the colour atlas and the UI);
//! the device context, the target bitmap and the brush live for one `flush`, after which the
//! device's cached resources are released (`ClearResources(0)`). The device is shared, so this
//! also drops the UI renderer's caches, which its next draw (in the same frame: the grid is drawn
//! first) refills: that costs CPU only on frames that rasterise new glyphs, and keeps the idle
//! memory at what the UI alone holds.
#![cfg_attr(
    not(feature = "test-support"),
    allow(
        unreachable_pub,
        dead_code,
        reason = "`pub` only for the integration tests (feature `test-support`); otherwise \
                  crate-private and consumed by the grid renderer (phase 3.1, Task 5)"
    )
)]

mod packer;
mod upload;

use crate::RenderError;
use crate::gpu::{Gpu, hresult_bits, map_err};
use crate::target::{ensure_same_device, invalid_arg};
use crate::text::{CellMetrics, FontSpec, TextSystem};
pub(crate) use packer::Packer;
use std::fmt;
pub(crate) use upload::{layout, whole_px};
use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Graphics::Direct2D::ID2D1Device;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11Device, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_WORD_WRAPPING_NO_WRAP,
    IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::core::w;

/// Capacity of `GlyphAtlas::new`, in cells.
///
/// More than the distinct glyphs of any ordinary screen. The texture is laid out close to a
/// square: about 0.7 x 0.7 Kpx (2.1 MiB) at 96 DPI and 1.4 x 1.5 Kpx (8.2 MiB) at 192 DPI.
const DEFAULT_CAPACITY_CELLS: usize = 4096;

/// What the atlas caches: one character in one style, one or two cells wide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlyphKey {
    /// The character.
    pub ch: char,
    /// Bold face.
    pub bold: bool,
    /// Italic face.
    pub italic: bool,
    /// Rasterised into two cells (East Asian wide characters).
    pub wide: bool,
}

/// Where a glyph lives in the atlas, in cells (atlas pixel = cell * cell size).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtlasSlot {
    /// Column of the slot's left cell.
    pub x: u16,
    /// Row of the slot.
    pub y: u16,
    /// 1, or 2 for a wide glyph.
    pub width_cells: u8,
}

/// A hand-drawn glyph ready for the texture: its pixel rectangle and BGRA rows
/// (r = g = b = coverage, a = 255).
struct BoxTile {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

/// The glyph atlas of one font at one size, on the `Gpu` it was created with.
pub struct GlyphAtlas {
    /// The device that owns the texture; `flush` and the accessors check the caller's `Gpu`.
    device: ID3D11Device,
    texture: ID3D11Texture2D,
    srv: ID3D11ShaderResourceView,
    d2d: ID2D1Device,
    /// Text formats indexed by `style_index` (regular, bold, italic, bold italic).
    formats: [IDWriteTextFormat; 4],
    metrics: CellMetrics,
    width_px: u32,
    height_px: u32,
    packer: Packer,
    /// Glyphs with a slot but not rasterised yet.
    pending: Vec<(GlyphKey, u32)>,
    /// What the formats read their font through (see `TextSystem`): last, to outlive them.
    _text: TextSystem,
}

impl fmt::Debug for GlyphAtlas {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GlyphAtlas")
            .field("width_px", &self.width_px)
            .field("height_px", &self.height_px)
            .field("len", &self.packer.entries.len())
            .field("capacity", &self.packer.capacity)
            .finish_non_exhaustive()
    }
}

impl GlyphAtlas {
    /// Creates an atlas of the default capacity (4096 cells) for `font`.
    ///
    /// # Errors
    /// As `with_capacity_cells`.
    pub fn new(text: &TextSystem, gpu: &Gpu, font: &FontSpec) -> Result<GlyphAtlas, RenderError> {
        Self::with_capacity_cells(text, gpu, font, DEFAULT_CAPACITY_CELLS)
    }

    /// Creates an atlas holding `cells` cells for `font`. A one-cell atlas grows to two cells
    /// (two columns), the least a wide glyph needs.
    ///
    /// # Errors
    /// `RenderError::Hresult(E_INVALIDARG)` if `cells` is 0 or the texture would exceed the
    /// Direct3D 11 size limit; `RenderError::FontUnavailable` if
    /// neither family of `font` is installed; `RenderError::DeviceLost` or
    /// `RenderError::Hresult` if a Direct3D, Direct2D or DirectWrite call fails.
    pub fn with_capacity_cells(
        text: &TextSystem,
        gpu: &Gpu,
        font: &FontSpec,
        cells: usize,
    ) -> Result<GlyphAtlas, RenderError> {
        let metrics = text.cell_metrics(font)?;
        let (cell_w, cell_h) = (whole_px(metrics.width_px), whole_px(metrics.height_px));
        if cells == 0 {
            return Err(invalid_arg());
        }
        let capacity = u32::try_from(cells.max(2)).map_err(|_| invalid_arg())?;
        let (cols, rows) = layout(capacity, cell_w, cell_h).ok_or_else(invalid_arg)?;
        let (width_px, height_px) = (cols * cell_w, rows * cell_h);

        let texture = create_texture(gpu, width_px, height_px)?;
        let srv = create_view(gpu, &texture)?;
        let d2d = gpu.d2d()?;

        let formats = [
            text_format(text, font, &metrics, 0)?,
            text_format(text, font, &metrics, 1)?,
            text_format(text, font, &metrics, 2)?,
            text_format(text, font, &metrics, 3)?,
        ];
        tracing::debug!(
            width_px,
            height_px,
            capacity,
            bytes = u64::from(width_px) * u64::from(height_px) * 4,
            "glyph atlas created"
        );
        Ok(GlyphAtlas {
            device: gpu.device().clone(),
            texture,
            srv,
            d2d,
            formats,
            metrics,
            width_px,
            height_px,
            packer: Packer::new(capacity, cols),
            pending: Vec::new(),
            _text: text.clone(),
        })
    }

    /// The slot of `key`, assigning one (and queuing the glyph for `flush`) on first use. Marks
    /// the glyph as used in the current frame.
    ///
    /// When the atlas is full, the glyph least recently used (by frame) is evicted; glyphs used
    /// in the current frame are never evicted, and the atlas is never cleared wholesale.
    ///
    /// # Errors
    /// `RenderError::AtlasFull` if every candidate slot holds a glyph used in the current frame; the atlas is unchanged and the caller draws the cell without a glyph.
    pub fn get_or_insert(&mut self, key: GlyphKey) -> Result<AtlasSlot, RenderError> {
        if let Some(slot) = self.lookup(key) {
            return Ok(slot);
        }
        let cell = self.packer.insert(key).ok_or(RenderError::AtlasFull)?;
        self.pending.push((key, cell));
        Ok(self.packer.slot(cell, key.wide))
    }

    /// The slot of `key` if it is already in the atlas, marking it as used in the current
    /// frame; never inserts.
    pub(crate) fn lookup(&mut self, key: GlyphKey) -> Option<AtlasSlot> {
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
        self.packer.entries.len()
    }

    /// Whether the atlas holds no glyph.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.packer.entries.is_empty()
    }

    /// Capacity in cells (a wide glyph takes two).
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.packer.capacity as usize
    }

    /// The cell metrics the atlas was built for.
    #[must_use]
    pub fn cell_metrics(&self) -> CellMetrics {
        self.metrics
    }

    /// Size of the atlas texture in pixels.
    #[must_use]
    pub fn size_px(&self) -> (u32, u32) {
        (self.width_px, self.height_px)
    }

    /// The shader resource view of the atlas texture, for `gpu`.
    ///
    /// # Errors
    /// `RenderError::Hresult(E_INVALIDARG)` if `gpu` is not the device that created the atlas.
    pub(crate) fn shader_view(&self, gpu: &Gpu) -> Result<&ID3D11ShaderResourceView, RenderError> {
        ensure_same_device(&self.device, gpu)?;
        Ok(&self.srv)
    }

    /// Copies the atlas texture back to the CPU (see `Offscreen::read_rgba` for the layout).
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

/// A view of mip 0 of `texture` in its own format.
pub(crate) fn create_view(
    gpu: &Gpu,
    texture: &ID3D11Texture2D,
) -> Result<ID3D11ShaderResourceView, RenderError> {
    let mut srv = None;
    // SAFETY: `texture` is a live texture of this device bound as a shader resource; a null
    // descriptor creates a view of mip 0 in the texture's own (UNORM) format.
    unsafe {
        gpu.device()
            .CreateShaderResourceView(texture, None, Some(&raw mut srv))
    }
    .map_err(map_err)?;
    srv.ok_or(RenderError::Hresult(hresult_bits(E_POINTER)))
}

/// Index into `GlyphAtlas::formats`.
fn style_index(bold: bool, italic: bool) -> usize {
    usize::from(bold) | usize::from(italic) << 1
}

pub(crate) fn create_texture(
    gpu: &Gpu,
    width: u32,
    height: u32,
) -> Result<ID3D11Texture2D, RenderError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: u32::from_ne_bytes(
            (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0).to_ne_bytes(),
        ),
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture = None;
    // SAFETY: `desc` describes a plain 2D texture with no initial data; the out-pointer refers
    // to a live local.
    unsafe {
        gpu.device()
            .CreateTexture2D(&raw const desc, None, Some(&raw mut texture))
    }
    .map_err(map_err)?;
    texture.ok_or(RenderError::Hresult(hresult_bits(E_POINTER)))
}

/// A text format for one style: the resolved family (medium or bold; a regular `JetBrains Mono` is
/// thin on black), the font size in pixels, no wrapping, and
/// a uniform line height equal to the cell with the baseline at the cell's baseline.
fn text_format(
    text: &TextSystem,
    font: &FontSpec,
    metrics: &CellMetrics,
    style: usize,
) -> Result<IDWriteTextFormat, RenderError> {
    let resolved = text.resolve(font)?;
    let weight: DWRITE_FONT_WEIGHT = if style & 1 == 0 {
        DWRITE_FONT_WEIGHT_MEDIUM
    } else {
        DWRITE_FONT_WEIGHT_BOLD
    };
    let slant: DWRITE_FONT_STYLE = if style & 2 == 0 {
        DWRITE_FONT_STYLE_NORMAL
    } else {
        DWRITE_FONT_STYLE_ITALIC
    };
    // SAFETY: `family` and the locale are NUL-terminated strings that outlive the calls.
    unsafe {
        let format = text
            .factory()
            .CreateTextFormat(
                &resolved.family,
                &resolved.fonts,
                weight,
                slant,
                DWRITE_FONT_STRETCH_NORMAL,
                font.size_px,
                w!("en-us"),
            )
            .map_err(map_err)?;
        format
            .SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)
            .map_err(map_err)?;
        format
            .SetLineSpacing(
                DWRITE_LINE_SPACING_METHOD_UNIFORM,
                metrics.height_px,
                metrics.baseline_px,
            )
            .map_err(map_err)?;
        Ok(format)
    }
}

#[cfg(test)]
mod tests;
