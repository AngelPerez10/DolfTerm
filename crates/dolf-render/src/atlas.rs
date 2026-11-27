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

use std::collections::HashMap;
use std::fmt;
use std::mem::ManuallyDrop;

use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1Device,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX,
    D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Device,
    ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE, DWRITE_FONT_STYLE_ITALIC,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_LINE_SPACING_METHOD_UNIFORM, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_WORD_WRAPPING_NO_WRAP, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::core::{Interface, w};

use crate::RenderError;
use crate::boxdraw;
use crate::gpu::{Gpu, hresult_bits, map_d2d_error, map_err};
use crate::target::{ensure_same_device, invalid_arg};
use crate::text::{CellMetrics, FontSpec, TextSystem};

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

    /// Rasterises every glyph queued by `get_or_insert` since the last successful flush.
    ///
    /// Each glyph is drawn once, white on black with grayscale antialiasing, clipped to its
    /// slot, with Direct2D `DrawText` (so DirectWrite's system font fallback applies). Colour
    /// fonts are drawn as monochrome outlines: the atlas holds coverage only.
    ///
    /// Box drawing and block elements (U+2500..U+259F, `boxdraw`) never reach the font: their
    /// coverage is computed on the CPU for the whole tile, in the same whole-pixel cells the
    /// texture is cut in and the grid shader samples, and uploaded with `UpdateSubresource`
    /// after Direct2D's `EndDraw`. Styles do not change them, and a shape that fills its tile
    /// meets the tile of the neighbouring cell without a seam.
    ///
    /// # Errors
    /// `RenderError::Hresult(E_INVALIDARG)` if `gpu` is not the device that created the atlas
    /// (nothing is drawn); `RenderError::DeviceLost` if the device is gone; `RenderError::Hresult`
    /// if Direct2D fails. On failure the queued glyphs stay queued (the box tiles already computed
    /// are dropped and computed again by the next flush).
    pub fn flush(&mut self, gpu: &Gpu) -> Result<(), RenderError> {
        ensure_same_device(&self.device, gpu)?;
        if self.pending.is_empty() {
            return Ok(());
        }
        let (text, tiles) = self.split_pending();
        if !text.is_empty() {
            let result = self.rasterise_text(&text);
            // SAFETY: releases Direct2D's cached resources; no drawing is in progress (every
            // user of the shared device draws on this thread, between its own BeginDraw and
            // EndDraw).
            unsafe { self.d2d.ClearResources(0) };
            result.map_err(|err| map_d2d_error(&err, "glyph rasterisation"))?;
        }
        // Direct2D has ended its drawing (EndDraw submitted it to the immediate context), so the
        // hand-drawn tiles are written after any text drawn into the texture.
        for tile in &tiles {
            self.upload_tile(gpu, tile);
        }
        self.pending.clear();
        Ok(())
    }

    /// The queued glyphs still in their slot, split into those drawn with `DrawText` (key and
    /// cell) and the hand-drawn box tiles (a box glyph whose coverage cannot be computed falls
    /// back to the font).
    fn split_pending(&self) -> (Vec<(GlyphKey, u32)>, Vec<BoxTile>) {
        let (cell_w, cell_h) = (
            whole_px(self.metrics.width_px),
            whole_px(self.metrics.height_px),
        );
        let mut text = Vec::new();
        let mut tiles = Vec::new();
        for &(key, cell) in &self.pending {
            // Skip glyphs evicted (and possibly replaced) since they were queued.
            if self.packer.cell_of(key) != Some(cell) {
                continue;
            }
            let slot = self.packer.slot(cell, key.wide);
            let width = u32::from(slot.width_cells) * cell_w;
            let shape = boxdraw::is_box_glyph(key.ch)
                .then(|| boxdraw::coverage(key.ch, width, cell_h))
                .flatten();
            match shape {
                Some(coverage) => tiles.push(BoxTile {
                    left: u32::from(slot.x) * cell_w,
                    top: u32::from(slot.y) * cell_h,
                    width,
                    height: cell_h,
                    bgra: coverage.iter().flat_map(|&c| [c, c, c, 255]).collect(),
                }),
                None => text.push((key, cell)),
            }
        }
        (text, tiles)
    }

    /// Writes `tile` into the atlas texture.
    fn upload_tile(&self, gpu: &Gpu, tile: &BoxTile) {
        let dst = D3D11_BOX {
            left: tile.left,
            top: tile.top,
            front: 0,
            right: tile.left + tile.width,
            bottom: tile.top + tile.height,
            back: 1,
        };
        debug_assert_eq!(
            tile.bgra.len(),
            tile.width as usize * tile.height as usize * 4
        );
        // SAFETY: the texture belongs to `gpu`'s device (checked by `flush`) and has usage
        // DEFAULT; the box lies inside it (the slot comes from the packer, whose layout fits the
        // texture); `bgra` holds `height` rows of `width * 4` bytes and outlives the call, which
        // copies it.
        unsafe {
            gpu.context().UpdateSubresource(
                &self.texture,
                0,
                Some(&raw const dst),
                tile.bgra.as_ptr().cast(),
                tile.width * 4,
                0,
            );
        }
    }

    fn rasterise_text(&self, text: &[(GlyphKey, u32)]) -> windows::core::Result<()> {
        let (cell_w, cell_h) = (self.metrics.width_px, self.metrics.height_px);
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            // 96 DPI: one DIP is one pixel, so the metrics and the font size apply unscaled.
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: ManuallyDrop::new(None),
        };
        let black = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        };
        let white = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        // SAFETY: every object is created from the live Direct2D device of the atlas's own
        // D3D device, and the target bitmap wraps the atlas texture (a B8G8R8A8 render target).
        // Drawing happens between BeginDraw and EndDraw; the target is reset before the
        // context is dropped.
        unsafe {
            let ctx = self
                .d2d
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let surface: IDXGISurface = self.texture.cast()?;
            let bitmap = ctx.CreateBitmapFromDxgiSurface(&surface, Some(&raw const props))?;
            let brush = ctx.CreateSolidColorBrush(&raw const white, None)?;
            ctx.SetTarget(&bitmap);
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            ctx.BeginDraw();
            let mut utf16 = [0u16; 2];
            for &(key, cell) in text {
                let slot = self.packer.slot(cell, key.wide);
                let left = f32::from(slot.x) * cell_w;
                let top = f32::from(slot.y) * cell_h;
                let rect = D2D_RECT_F {
                    left,
                    top,
                    right: left + f32::from(slot.width_cells) * cell_w,
                    bottom: top + cell_h,
                };
                ctx.PushAxisAlignedClip(&raw const rect, D2D1_ANTIALIAS_MODE_ALIASED);
                ctx.Clear(Some(&raw const black));
                ctx.DrawText(
                    key.ch.encode_utf16(&mut utf16),
                    &self.formats[style_index(key.bold, key.italic)],
                    &raw const rect,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                ctx.PopAxisAlignedClip();
            }
            let drawn = ctx.EndDraw(None, None);
            ctx.SetTarget(None);
            drawn
        }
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

/// A whole-pixel metric as an integer (metrics are whole, positive pixel values).
pub(crate) fn whole_px(v: f32) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are whole pixels between 1 and a few hundred"
    )]
    let px = v.max(1.0) as u32;
    px
}

/// Columns and rows of the cell grid: as close to a square texture as possible, at least two
/// columns (for wide glyphs). `None` if `capacity < 2` or the texture would be too large.
pub(crate) fn layout(capacity: u32, cell_w: u32, cell_h: u32) -> Option<(u32, u32)> {
    if capacity < 2 || cell_w == 0 || cell_h == 0 {
        return None;
    }
    // Smallest `cols` with cols * cell_w >= rows * cell_h, i.e. cols^2 * w >= capacity * h.
    let target = u64::from(capacity) * u64::from(cell_h);
    let mut cols = (target / u64::from(cell_w)).isqrt();
    while cols * cols * u64::from(cell_w) < target {
        cols += 1;
    }
    let cols = u32::try_from(cols.clamp(2, u64::from(capacity))).ok()?;
    let rows = capacity.div_ceil(cols);
    let max = D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION;
    let fits = cols.checked_mul(cell_w)? <= max && rows.checked_mul(cell_h)? <= max;
    fits.then_some((cols, rows))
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

/// A text format for one style: the resolved family, the font size in pixels, no wrapping, and
/// a uniform line height equal to the cell with the baseline at the cell's baseline.
fn text_format(
    text: &TextSystem,
    font: &FontSpec,
    metrics: &CellMetrics,
    style: usize,
) -> Result<IDWriteTextFormat, RenderError> {
    let (family, _) = text.resolve(font)?;
    let weight: DWRITE_FONT_WEIGHT = if style & 1 == 0 {
        DWRITE_FONT_WEIGHT_NORMAL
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
                &family,
                text.fonts(),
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

// ---------------------------------------------------------------------------------------------

/// Slot allocation and LRU bookkeeping, independent of the GPU.
///
/// Cells are numbered row-major (`cell = row * cols + col`), `0..capacity`. Each cell records
/// the glyph occupying it and the last frame that glyph was used (0 = empty; frames start at 1).
#[derive(Debug)]
pub(crate) struct Packer {
    pub(crate) capacity: u32,
    cols: u32,
    /// Current frame; incremented by `begin_frame` of the atlas.
    pub(crate) frame: u64,
    entries: HashMap<GlyphKey, Entry>,
    cell_key: Vec<Option<GlyphKey>>,
    cell_frame: Vec<u64>,
    /// Every cell at or after `fresh` has never been used: the fast path while filling up.
    fresh: u32,
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    /// First (left) cell of the slot.
    cell: u32,
    last_frame: u64,
}

impl Packer {
    pub(crate) fn new(capacity: u32, cols: u32) -> Packer {
        Packer {
            capacity,
            cols,
            frame: 1,
            entries: HashMap::new(),
            cell_key: vec![None; capacity as usize],
            cell_frame: vec![0; capacity as usize],
            fresh: 0,
        }
    }

    /// Number of glyphs placed.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn slot(&self, cell: u32, wide: bool) -> AtlasSlot {
        // `layout` keeps cols and rows within the 16384 texture limit, so both fit in u16.
        let to_u16 = |v: u32| u16::try_from(v).unwrap_or(u16::MAX);
        AtlasSlot {
            x: to_u16(cell % self.cols),
            y: to_u16(cell / self.cols),
            width_cells: if wide { 2 } else { 1 },
        }
    }

    fn cells(cell: u32, wide: bool) -> std::ops::Range<u32> {
        cell..cell + if wide { 2 } else { 1 }
    }

    pub(crate) fn cell_of(&self, key: GlyphKey) -> Option<u32> {
        self.entries.get(&key).map(|e| e.cell)
    }

    /// Marks `key` as used in the current frame; its first cell if present.
    pub(crate) fn touch(&mut self, key: GlyphKey) -> Option<u32> {
        let frame = self.frame;
        let entry = self.entries.get_mut(&key)?;
        if entry.last_frame != frame {
            entry.last_frame = frame;
            for c in Self::cells(entry.cell, key.wide) {
                self.cell_frame[c as usize] = frame;
            }
        }
        Some(entry.cell)
    }

    /// Places a new glyph, evicting least recently used ones if needed. `None` if every
    /// candidate position holds a glyph used in the current frame.
    pub(crate) fn insert(&mut self, key: GlyphKey) -> Option<u32> {
        debug_assert!(!self.entries.contains_key(&key));
        let cell = self
            .take_fresh(key.wide)
            .or_else(|| self.evict_for(key.wide))?;
        // An evicting placement may cover never-used cells at `fresh` (a wide pair at the end
        // of the atlas): move `fresh` past it so the fast path never hands those cells out again.
        self.fresh = self.fresh.max(Self::cells(cell, key.wide).end);
        for c in Self::cells(cell, key.wide) {
            self.cell_key[c as usize] = Some(key);
            self.cell_frame[c as usize] = self.frame;
        }
        self.entries.insert(
            key,
            Entry {
                cell,
                last_frame: self.frame,
            },
        );
        Some(cell)
    }

    /// Whether a slot of the given width can start at `cell` (a wide one needs two cells of
    /// the same row).
    fn fits(&self, cell: u32, wide: bool) -> bool {
        if wide {
            cell % self.cols != self.cols - 1 && cell + 1 < self.capacity
        } else {
            cell < self.capacity
        }
    }

    fn take_fresh(&mut self, wide: bool) -> Option<u32> {
        let mut cell = self.fresh;
        if wide && cell < self.capacity && cell % self.cols == self.cols - 1 {
            // The skipped last cell of the row stays empty; `evict_for` finds it later.
            cell += 1;
        }
        if !self.fits(cell, wide) {
            return None;
        }
        self.fresh = cell + if wide { 2 } else { 1 };
        Some(cell)
    }

    /// Frees the position whose occupants were used least recently (empty cells count as never
    /// used; ties go to the lowest cell) and returns it, or `None` if every position holds a
    /// glyph of the current frame.
    fn evict_for(&mut self, wide: bool) -> Option<u32> {
        let mut best: Option<(u64, u32)> = None;
        for cell in 0..self.capacity {
            if !self.fits(cell, wide) {
                continue;
            }
            let score = Self::cells(cell, wide)
                .map(|c| self.cell_frame[c as usize])
                .max()
                .unwrap_or(0);
            if best.is_none_or(|(s, _)| score < s) {
                best = Some((score, cell));
                if score == 0 {
                    break;
                }
            }
        }
        let (score, cell) = best?;
        if score >= self.frame {
            return None;
        }
        for c in Self::cells(cell, wide) {
            if let Some(victim) = self.cell_key[c as usize] {
                self.evict(victim);
            }
        }
        Some(cell)
    }

    /// Rebuilds the occupancy from `entries` and checks it against `cell_key`/`cell_frame`:
    /// every cell has at most one owner, owners and frames agree, and no cell at or after
    /// `fresh` is occupied.
    #[cfg(test)]
    fn check_invariants(&self) {
        let mut owner: Vec<Option<GlyphKey>> = vec![None; self.capacity as usize];
        for (key, entry) in &self.entries {
            assert!(self.fits(entry.cell, key.wide), "{key:?} at {}", entry.cell);
            for c in Self::cells(entry.cell, key.wide) {
                let slot = &mut owner[c as usize];
                assert!(slot.is_none(), "cell {c} owned by {slot:?} and {key:?}");
                *slot = Some(*key);
                assert_eq!(self.cell_frame[c as usize], entry.last_frame, "cell {c}");
                assert!(
                    c < self.fresh,
                    "occupied cell {c} at or after fresh {}",
                    self.fresh
                );
            }
        }
        assert_eq!(owner, self.cell_key);
        for (c, key) in self.cell_key.iter().enumerate() {
            if key.is_none() {
                assert_eq!(self.cell_frame[c], 0, "empty cell {c} has a frame");
            }
        }
    }

    fn evict(&mut self, key: GlyphKey) {
        if let Some(entry) = self.entries.remove(&key) {
            for c in Self::cells(entry.cell, key.wide) {
                self.cell_key[c as usize] = None;
                self.cell_frame[c as usize] = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{GlyphKey, Packer, layout};

    fn key(ch: char, wide: bool) -> GlyphKey {
        GlyphKey {
            ch,
            bold: false,
            italic: false,
            wide,
        }
    }

    fn wide(ch: char) -> GlyphKey {
        key(ch, true)
    }

    fn narrow(ch: char) -> GlyphKey {
        key(ch, false)
    }

    /// Inserts `k` and checks the packer's invariants afterwards.
    fn insert(p: &mut Packer, k: GlyphKey) -> Option<u32> {
        let cell = p.insert(k);
        p.check_invariants();
        cell
    }

    #[test]
    fn wide_eviction_near_the_fresh_end_never_overlaps_a_later_glyph() {
        // Reviewer repro: a wide glyph placed by eviction over the never-used cell at `fresh`
        // must not leave that cell available to the fresh path.
        let mut p = Packer::new(4, 2);
        assert_eq!(insert(&mut p, narrow('a')), Some(0));
        assert_eq!(insert(&mut p, narrow('b')), Some(1));
        assert_eq!(insert(&mut p, narrow('c')), Some(2));
        p.frame += 1;
        p.touch(narrow('a'));
        p.touch(narrow('b'));
        assert_eq!(insert(&mut p, wide('W')), Some(2));
        // Every cell now holds a glyph of the current frame.
        assert_eq!(insert(&mut p, narrow('d')), None);
        assert_eq!(p.cell_of(wide('W')), Some(2));
        p.frame += 1;
        p.touch(narrow('a'));
        p.touch(narrow('b'));
        assert_eq!(insert(&mut p, narrow('d')), Some(2), "W is evicted whole");
        assert_eq!(insert(&mut p, narrow('e')), Some(3));
    }

    #[test]
    fn wide_insert_evicting_half_of_a_wide_glyph_frees_all_of_it() {
        // One row of 4 cells: e(0), W(1-2), g(3), all from frame 1.
        let mut p = Packer::new(4, 4);
        assert_eq!(insert(&mut p, narrow('e')), Some(0));
        assert_eq!(insert(&mut p, wide('W')), Some(1));
        assert_eq!(insert(&mut p, narrow('g')), Some(3));
        p.frame += 1;
        // Ties go to the lowest position: cells 0-1, which evicts 'e' and the left half of W.
        assert_eq!(insert(&mut p, wide('X')), Some(0));
        assert!(p.cell_of(wide('W')).is_none());
        assert!(p.cell_of(narrow('e')).is_none());
        // A narrow glyph after the evicting wide insert takes the freed right half of W.
        assert_eq!(insert(&mut p, narrow('h')), Some(2));
        assert_eq!(
            insert(&mut p, narrow('i')),
            Some(3),
            "'g' (frame 1) is evicted"
        );
        assert_eq!(p.entries.len(), 3);
    }

    #[test]
    fn narrow_insert_after_an_evicting_wide_insert_is_placed_apart() {
        let mut p = Packer::new(6, 3);
        for ch in "abcdef".chars() {
            insert(&mut p, narrow(ch));
        }
        p.frame += 1;
        p.touch(narrow('a'));
        let w = insert(&mut p, wide('W')).unwrap();
        let n = insert(&mut p, narrow('n')).unwrap();
        assert!(n < w || n > w + 1, "narrow {n} overlaps wide {w}");
    }

    #[test]
    fn random_mixed_workload_keeps_every_cell_with_one_owner() {
        // 14 cells in rows of 4: the last row (cells 12-13) holds exactly one wide pair.
        let mut p = Packer::new(14, 4);
        let mut state: u32 = 0x2545_f491;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        for _ in 0..5000 {
            let r = next();
            if r % 7 == 0 {
                p.frame += 1;
            }
            let ch = char::from(b'a' + u8::try_from(r % 20).unwrap());
            let k = key(ch, r & 0x100 != 0);
            if p.touch(k).is_none() {
                insert(&mut p, k);
            }
            p.check_invariants();
        }
    }

    #[test]
    fn layout_is_close_to_square_and_bounded() {
        // 8x16 cells: 91 columns (728 px) by 46 rows (736 px).
        assert_eq!(layout(4096, 8, 16), Some((91, 46)));
        assert_eq!(layout(2, 8, 16), Some((2, 1)));
        assert_eq!(layout(4, 8, 16), Some((3, 2)));
        assert_eq!(layout(1, 8, 16), None);
        assert_eq!(layout(100_000_000, 8, 16), None);
    }

    #[test]
    fn wide_glyph_skips_the_last_cell_of_a_row_and_reuses_it_later() {
        let mut p = Packer::new(6, 3);
        assert_eq!(p.insert(key('a', false)), Some(0));
        assert_eq!(p.insert(key('b', false)), Some(1));
        // Cell 2 is the last of row 0: the wide glyph goes to cells 3-4.
        assert_eq!(p.insert(key('W', true)), Some(3));
        assert_eq!(p.insert(key('c', false)), Some(5));
        // Fresh cells are exhausted; the skipped empty cell 2 is used before any eviction.
        assert_eq!(p.insert(key('d', false)), Some(2));
        assert_eq!(p.entries.len(), 5);
    }

    #[test]
    fn evicting_a_wide_glyph_frees_both_cells() {
        let mut p = Packer::new(2, 2);
        assert_eq!(p.insert(key('W', true)), Some(0));
        p.frame += 1;
        assert_eq!(p.insert(key('a', false)), Some(0));
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.insert(key('b', false)), Some(1), "cell 1 was freed too");
    }

    #[test]
    fn least_recent_frame_is_evicted_first() {
        let mut p = Packer::new(3, 3);
        p.insert(key('a', false));
        p.frame += 1;
        p.insert(key('b', false));
        p.frame += 1;
        p.insert(key('c', false));
        p.touch(key('a', false));
        p.frame += 1;
        // 'b' (frame 2) is older than 'a' (touched in frame 3) and 'c' (frame 3).
        assert_eq!(p.insert(key('d', false)), Some(1));
        assert!(p.cell_of(key('b', false)).is_none());
    }
}
