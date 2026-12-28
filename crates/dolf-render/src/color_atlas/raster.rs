//! Drawing the pending glyphs in colour.

use std::mem::ManuallyDrop;

use windows::Win32::Foundation::DWRITE_E_NOCOLOR;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_COLOR_BITMAP_GLYPH_SNAP_OPTION_DEFAULT,
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1DeviceContext4,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_COLOR_GLYPH_RUN1, DWRITE_GLYPH_METRICS, DWRITE_MEASURING_MODE_NATURAL,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::core::Interface;

use super::ColorAtlas;
use super::classifier::{glyph_index, is_bitmap_format};
use super::glyph_run::OneGlyphRun;
use crate::atlas::GlyphKey;

/// Palette index of a layer drawn in the text colour (`DWRITE_COLOR_GLYPH_RUN::paletteIndex`).
const TEXT_COLOR_PALETTE_INDEX: u16 = 0xffff;

impl ColorAtlas {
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
    pub(super) fn rasterise_pending(&self) -> windows::core::Result<()> {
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
}
