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

use std::fmt;
use std::mem::ManuallyDrop;

use windows::Win32::Foundation::DWRITE_E_NOCOLOR;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_COLOR_BITMAP_GLYPH_SNAP_OPTION_DEFAULT,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1Device,
    ID2D1DeviceContext4,
};
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11ShaderResourceView, ID3D11Texture2D,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_COLOR_GLYPH_RUN1, DWRITE_FONT_METRICS, DWRITE_GLYPH_IMAGE_FORMATS,
    DWRITE_GLYPH_IMAGE_FORMATS_CFF, DWRITE_GLYPH_IMAGE_FORMATS_COLR,
    DWRITE_GLYPH_IMAGE_FORMATS_JPEG, DWRITE_GLYPH_IMAGE_FORMATS_PNG,
    DWRITE_GLYPH_IMAGE_FORMATS_PREMULTIPLIED_B8G8R8A8, DWRITE_GLYPH_IMAGE_FORMATS_TIFF,
    DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE, DWRITE_GLYPH_METRICS, DWRITE_GLYPH_RUN,
    DWRITE_MEASURING_MODE_NATURAL, IDWriteColorGlyphRunEnumerator1, IDWriteFactory4, IDWriteFont,
    IDWriteFontFace,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::core::Interface;

use crate::RenderError;
use crate::atlas::{AtlasSlot, GlyphKey, Packer, create_texture, create_view, layout, whole_px};
use crate::gpu::{Gpu, map_d2d_error, map_err};
use crate::target::{ensure_same_device, invalid_arg};
use crate::text::{CellMetrics, FontSpec, TextSystem};

/// Capacity of the colour atlas, in double cells (one wide glyph each; a narrow colour glyph
/// takes half of one). About 0.3 MiB at 96 DPI.
pub const COLOR_ATLAS_CELLS: usize = 256;

/// The family colour glyphs are drawn from.
pub(crate) const COLOR_FONT_FAMILY: &str = "Segoe UI Emoji";

/// Palette index of a layer drawn in the text colour (`DWRITE_COLOR_GLYPH_RUN::paletteIndex`).
const TEXT_COLOR_PALETTE_INDEX: u16 = 0xffff;

/// Glyph image formats requested from `TranslateColorGlyphRun`: everything Direct2D draws
/// without the SVG and `COLRv1` paint-tree paths.
fn wanted_formats() -> DWRITE_GLYPH_IMAGE_FORMATS {
    DWRITE_GLYPH_IMAGE_FORMATS(
        DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE.0
            | DWRITE_GLYPH_IMAGE_FORMATS_CFF.0
            | DWRITE_GLYPH_IMAGE_FORMATS_COLR.0
            | DWRITE_GLYPH_IMAGE_FORMATS_PNG.0
            | DWRITE_GLYPH_IMAGE_FORMATS_JPEG.0
            | DWRITE_GLYPH_IMAGE_FORMATS_TIFF.0
            | DWRITE_GLYPH_IMAGE_FORMATS_PREMULTIPLIED_B8G8R8A8.0,
    )
}

/// Whether a layer of this format is a bitmap (`DrawColorBitmapGlyphRun`) rather than an
/// outline (`DrawGlyphRun`).
fn is_bitmap_format(format: DWRITE_GLYPH_IMAGE_FORMATS) -> bool {
    let bitmaps = DWRITE_GLYPH_IMAGE_FORMATS_PNG.0
        | DWRITE_GLYPH_IMAGE_FORMATS_JPEG.0
        | DWRITE_GLYPH_IMAGE_FORMATS_TIFF.0
        | DWRITE_GLYPH_IMAGE_FORMATS_PREMULTIPLIED_B8G8R8A8.0;
    format.0 & bitmaps != 0
}

/// The regular face of `COLOR_FONT_FAMILY`, or `None` if it is not installed.
fn color_face(text: &TextSystem) -> Result<Option<IDWriteFontFace>, RenderError> {
    let spec = FontSpec {
        family: COLOR_FONT_FAMILY.to_owned(),
        fallback: COLOR_FONT_FAMILY.to_owned(),
        size_px: 1.0,
    };
    match text.resolve(&spec) {
        // SAFETY: plain factory call on a live font.
        Ok((_, font)) => unsafe { font.CreateFontFace() }.map(Some).map_err(map_err),
        Err(RenderError::FontUnavailable) => Ok(None),
        Err(err) => Err(err),
    }
}

/// The glyph index of `ch` in `face` (0 if the face lacks it).
fn glyph_index(face: &IDWriteFontFace, ch: char) -> windows::core::Result<u16> {
    let code_point = u32::from(ch);
    let mut glyph = 0u16;
    // SAFETY: one code point in, one glyph index out; both point to live locals.
    unsafe { face.GetGlyphIndices(&raw const code_point, 1, &raw mut glyph) }?;
    Ok(glyph)
}

/// A one-glyph run that owns a reference to its face (released on drop).
struct OneGlyphRun {
    run: DWRITE_GLYPH_RUN,
    /// The glyph index `run.glyphIndices` points to; boxed so the pointer survives moves.
    _glyph: Box<u16>,
}

impl OneGlyphRun {
    fn new(face: &IDWriteFontFace, glyph: u16, em_px: f32) -> OneGlyphRun {
        let glyph = Box::new(glyph);
        let run = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(face.clone())),
            fontEmSize: em_px,
            glyphCount: 1,
            glyphIndices: &raw const *glyph,
            glyphAdvances: std::ptr::null(),
            glyphOffsets: std::ptr::null(),
            isSideways: false.into(),
            bidiLevel: 0,
        };
        OneGlyphRun { run, _glyph: glyph }
    }

    /// The colour layers of the run with its baseline at the origin; `DWRITE_E_NOCOLOR` if the
    /// glyph has none in the wanted formats.
    #[expect(
        clippy::default_trait_access,
        reason = "`windows` does not re-export `windows_numerics::Vector2`, so it cannot be named"
    )]
    fn colour_layers(
        &self,
        factory: &IDWriteFactory4,
    ) -> windows::core::Result<IDWriteColorGlyphRunEnumerator1> {
        // SAFETY: the run is fully initialised and outlives the call (its face is held by the
        // run, its glyph index by `_glyph`); no description, transform or palette override.
        unsafe {
            factory.TranslateColorGlyphRun(
                Default::default(),
                &raw const self.run,
                None,
                wanted_formats(),
                DWRITE_MEASURING_MODE_NATURAL,
                None,
                0,
            )
        }
    }
}

impl Drop for OneGlyphRun {
    fn drop(&mut self) {
        // SAFETY: `fontFace` was created with a cloned reference in `new` and is dropped once.
        unsafe { ManuallyDrop::drop(&mut self.run.fontFace) };
    }
}

/// Decides which characters are drawn from the colour atlas.
///
/// A character is a colour glyph when its cell is wide or the terminal font lacks it, and
/// `COLOR_FONT_FAMILY` has a colour glyph for it. The terminal font and the colour face are
/// loaded on first use, so a screen the terminal font covers loads neither.
#[derive(Default)]
pub(crate) struct ColorClassifier {
    factory: Option<IDWriteFactory4>,
    primary: Option<IDWriteFont>,
    /// The colour face, once `face_loaded` (`None` then: the family is not installed).
    face: Option<IDWriteFontFace>,
    face_loaded: bool,
}

impl fmt::Debug for ColorClassifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ColorClassifier").finish_non_exhaustive()
    }
}

impl ColorClassifier {
    /// Whether `key` is drawn as a colour glyph with `font` as the terminal font. Failures of
    /// DirectWrite count as "not colour" (the glyph is then drawn in grayscale).
    pub(crate) fn is_colour(&mut self, text: &TextSystem, font: &FontSpec, key: GlyphKey) -> bool {
        match self.classify(text, font, key) {
            Ok(colour) => colour,
            Err(err) => {
                tracing::debug!(error = %err, "colour glyph classification failed");
                false
            }
        }
    }

    fn classify(
        &mut self,
        text: &TextSystem,
        font: &FontSpec,
        key: GlyphKey,
    ) -> Result<bool, RenderError> {
        if !key.wide {
            if self.primary.is_none() {
                self.primary = Some(text.resolve(font)?.1);
            }
            if let Some(primary) = &self.primary {
                // SAFETY: plain query on a live font.
                if unsafe { primary.HasCharacter(u32::from(key.ch)) }
                    .map_err(map_err)?
                    .as_bool()
                {
                    return Ok(false);
                }
            }
        }
        if !self.face_loaded {
            self.face = color_face(text)?;
            self.face_loaded = true;
        }
        let Some(face) = &self.face else {
            return Ok(false);
        };
        let glyph = glyph_index(face, key.ch).map_err(map_err)?;
        if glyph == 0 {
            return Ok(false);
        }
        if self.factory.is_none() {
            self.factory = Some(text.factory().cast().map_err(map_err)?);
        }
        let Some(factory) = &self.factory else {
            return Ok(false);
        };
        match OneGlyphRun::new(face, glyph, font.size_px).colour_layers(factory) {
            Ok(_) => Ok(true),
            Err(err) if err.code() == DWRITE_E_NOCOLOR => Ok(false),
            Err(err) => Err(map_err(err)),
        }
    }
}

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

    /// Em size and baseline origin of `glyph` in a slot of `width_cells` cells at (left, top):
    /// the terminal em size, shrunk if the glyph's advance or the face's line height would not
    /// fit, centred, on whole pixels.
    fn placement(
        &self,
        glyph: u16,
        width_cells: u8,
        left: f32,
        top: f32,
    ) -> windows::core::Result<(f32, f32, f32)> {
        let mut gm = DWRITE_GLYPH_METRICS::default();
        // SAFETY: one glyph index in, one metrics record out; both point to live locals.
        unsafe {
            self.face
                .GetDesignGlyphMetrics(&raw const glyph, 1, &raw mut gm, false)
        }?;
        let fm = &self.face_metrics;
        let unit = self.em_px / f32::from(fm.designUnitsPerEm.max(1));
        #[expect(
            clippy::cast_precision_loss,
            reason = "glyph advances in design units are far below 2^24"
        )]
        let advance = (gm.advanceWidth as f32 * unit).max(1.0);
        let height = ((f32::from(fm.ascent) + f32::from(fm.descent)) * unit).max(1.0);
        let slot_w = f32::from(width_cells) * self.metrics.width_px;
        let slot_h = self.metrics.height_px;
        let k = (slot_w / advance).min(slot_h / height).min(1.0);
        let x = left + ((slot_w - advance * k) / 2.0).round();
        let y = top + ((slot_h - height * k) / 2.0 + f32::from(fm.ascent) * unit * k).round();
        Ok((self.em_px * k, x, y))
    }

    #[expect(
        clippy::default_trait_access,
        reason = "`windows` does not re-export `windows_numerics::Matrix3x2`, so it cannot be named"
    )]
    fn rasterise_pending(&self) -> windows::core::Result<()> {
        let (cell_w, cell_h) = (self.metrics.width_px, self.metrics.height_px);
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            // 96 DPI: one DIP is one pixel.
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: ManuallyDrop::new(None),
        };
        let transparent = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        let white = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        // SAFETY: every object is created from the live Direct2D device of the atlas's own D3D
        // device, and the target bitmap wraps the atlas texture (a B8G8R8A8 render target).
        // Drawing happens between BeginDraw and EndDraw; the glyph runs passed to Direct2D are
        // either owned by a live `OneGlyphRun` or returned by a live enumerator whose current
        // run stays valid until its next `MoveNext`. The target is reset before the context is
        // dropped.
        unsafe {
            let ctx: ID2D1DeviceContext4 = self
                .d2d
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?
                .cast()?;
            let surface: IDXGISurface = self.texture.cast()?;
            let bitmap = ctx.CreateBitmapFromDxgiSurface(&surface, Some(&raw const props))?;
            let brush = ctx.CreateSolidColorBrush(&raw const white, None)?;
            ctx.SetTarget(&bitmap);
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            ctx.BeginDraw();
            let mut identity = Default::default();
            ctx.GetTransform(&raw mut identity);
            let mut result = Ok(());
            for &(key, cell) in &self.pending {
                // Skip glyphs evicted (and possibly replaced) since they were queued.
                if self.packer.cell_of(key) != Some(cell) {
                    continue;
                }
                let slot = self.packer.slot(cell, key.wide);
                let left = f32::from(slot.x) * cell_w;
                let top = f32::from(slot.y) * cell_h;
                let rect = D2D_RECT_F {
                    left,
                    top,
                    right: left + f32::from(slot.width_cells) * cell_w,
                    bottom: top + cell_h,
                };
                ctx.SetTransform(&raw const identity);
                ctx.PushAxisAlignedClip(&raw const rect, D2D1_ANTIALIAS_MODE_ALIASED);
                ctx.Clear(Some(&raw const transparent));
                let drawn = self.draw_glyph(&ctx, &brush, key, slot.width_cells, left, top);
                ctx.SetTransform(&raw const identity);
                ctx.PopAxisAlignedClip();
                if let Err(err) = drawn {
                    result = Err(err);
                    break;
                }
            }
            let ended = ctx.EndDraw(None, None);
            ctx.SetTarget(None);
            result.and(ended)
        }
    }

    /// Draws one glyph whose slot starts at (left, top), inside `BeginDraw`/`EndDraw`.
    ///
    /// # Safety
    /// `ctx` is drawing (between `BeginDraw` and `EndDraw`) and `brush` belongs to it.
    #[expect(
        clippy::default_trait_access,
        reason = "`windows` does not re-export the `windows_numerics` types, so they cannot be named"
    )]
    unsafe fn draw_glyph(
        &self,
        ctx: &ID2D1DeviceContext4,
        brush: &windows::Win32::Graphics::Direct2D::ID2D1SolidColorBrush,
        key: GlyphKey,
        width_cells: u8,
        left: f32,
        top: f32,
    ) -> windows::core::Result<()> {
        let glyph = glyph_index(&self.face, key.ch)?;
        if glyph == 0 {
            return Ok(());
        }
        let (em_px, x, y) = self.placement(glyph, width_cells, left, top)?;
        let run = OneGlyphRun::new(&self.face, glyph, em_px);
        let white = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        // Moves the drawing origin to the baseline (x + dx, y + dy).
        let place = |dx: f32, dy: f32| {
            let mut t = Default::default();
            // SAFETY: plain state calls on the drawing context; the out-pointer is a live local.
            unsafe {
                ctx.GetTransform(&raw mut t);
                t.M31 = x + dx;
                t.M32 = y + dy;
                ctx.SetTransform(&raw const t);
            }
        };
        let layers = match run.colour_layers(&self.factory) {
            Ok(layers) => layers,
            Err(err) if err.code() == DWRITE_E_NOCOLOR => {
                // Not a colour glyph after all: draw its outline in white.
                place(0.0, 0.0);
                // SAFETY: as documented for this function; the run outlives the call.
                unsafe {
                    brush.SetColor(&raw const white);
                    ctx.DrawGlyphRun(
                        Default::default(),
                        &raw const run.run,
                        None,
                        brush,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                return Ok(());
            }
            Err(err) => return Err(err),
        };
        // SAFETY: the enumerator is live; each current run is read before the next `MoveNext`,
        // and its glyph run (face, indices) is owned by the enumerator.
        unsafe {
            while layers.MoveNext()?.as_bool() {
                let layer: &DWRITE_COLOR_GLYPH_RUN1 = &*layers.GetCurrentRun()?;
                let base = &layer.Base;
                place(base.baselineOriginX, base.baselineOriginY);
                if is_bitmap_format(layer.glyphImageFormat) {
                    ctx.DrawColorBitmapGlyphRun(
                        layer.glyphImageFormat,
                        Default::default(),
                        &raw const base.glyphRun,
                        layer.measuringMode,
                        D2D1_COLOR_BITMAP_GLYPH_SNAP_OPTION_DEFAULT,
                    );
                } else {
                    let color = if base.paletteIndex == TEXT_COLOR_PALETTE_INDEX {
                        white
                    } else {
                        D2D1_COLOR_F {
                            r: base.runColor.r,
                            g: base.runColor.g,
                            b: base.runColor.b,
                            a: base.runColor.a,
                        }
                    };
                    brush.SetColor(&raw const color);
                    ctx.DrawGlyphRun(
                        Default::default(),
                        &raw const base.glyphRun,
                        None,
                        brush,
                        layer.measuringMode,
                    );
                }
            }
        }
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
mod tests {
    use super::{is_bitmap_format, wanted_formats};
    use windows::Win32::Graphics::DirectWrite::{
        DWRITE_GLYPH_IMAGE_FORMATS_COLR, DWRITE_GLYPH_IMAGE_FORMATS_COLR_PAINT_TREE,
        DWRITE_GLYPH_IMAGE_FORMATS_PNG, DWRITE_GLYPH_IMAGE_FORMATS_SVG,
        DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE,
    };

    #[test]
    fn svg_and_paint_tree_formats_are_never_requested() {
        let f = wanted_formats().0;
        assert_eq!(f & DWRITE_GLYPH_IMAGE_FORMATS_SVG.0, 0);
        assert_eq!(f & DWRITE_GLYPH_IMAGE_FORMATS_COLR_PAINT_TREE.0, 0);
        assert_ne!(f & DWRITE_GLYPH_IMAGE_FORMATS_COLR.0, 0);
    }

    #[test]
    fn bitmap_formats_are_told_apart_from_outlines() {
        assert!(is_bitmap_format(DWRITE_GLYPH_IMAGE_FORMATS_PNG));
        assert!(!is_bitmap_format(DWRITE_GLYPH_IMAGE_FORMATS_COLR));
        assert!(!is_bitmap_format(DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE));
    }
}
