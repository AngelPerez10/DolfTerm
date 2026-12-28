//! Rasterising the pending glyphs and copying them to the texture.

use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_ALIASED, D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET,
    D2D1_BITMAP_PROPERTIES1, D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::Direct3D11::{D3D11_BOX, D3D11_REQ_TEXTURE2D_U_OR_V_DIMENSION};
use windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGISurface;
use windows::core::Interface;

use super::{BoxTile, GlyphAtlas, GlyphKey, style_index};
use crate::RenderError;
use crate::boxdraw;
use crate::gpu::{Gpu, map_d2d_error};
use crate::target::ensure_same_device;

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

impl GlyphAtlas {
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
}
