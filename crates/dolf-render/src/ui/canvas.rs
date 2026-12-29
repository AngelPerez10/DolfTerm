//! `UiRenderer`: one Direct2D device context drawing the UI canvas over a render target.

mod d2d;
mod emoji;

use std::fmt;

use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;
use windows::Win32::Graphics::Direct2D::{
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1Device,
    ID2D1DeviceContext, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;

use crate::RenderError;
use crate::gpu::{Gpu, map_d2d_error, map_err};
use crate::target::{RenderTarget, ensure_same_device, invalid_arg};
use crate::text::TextSystem;
use crate::ui::Canvas;
use crate::ui::fonts::{CachedLayout, UiFonts};
use crate::ui::logos::LogoAtlas;
use crate::ui::text::{CACHE_CAPACITY, LayoutCache};
use d2d::D2dCanvas;

/// Highest DPI `UiRenderer::draw` accepts (1000 % scaling); Windows tops out at 500 %.
const MAX_DPI: u32 = 960;

/// Draws the UI canvas with Direct2D over a render target, on top of what the grid renderer
/// drew there (it never clears).
///
/// Keeps one device context, one solid colour brush (recoloured for every call) and a bounded
/// cache of text layouts. The Direct2D bitmap over the target is cached by the target itself and
/// released before `Surface::resize`, so resizing needs no cooperation from the caller.
pub struct UiRenderer {
    /// The D3D device of the `Gpu` the renderer was created for.
    device: ID3D11Device,
    _d2d: ID2D1Device,
    ctx: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    dpi: u32,
    /// Agent logos rasterised on the CPU; emptied when the DPI changes.
    logos: LogoAtlas,
    /// Declared before `fonts`: cached layouts are released before the fonts they use.
    cache: LayoutCache<CachedLayout>,
    fonts: UiFonts,
}

impl fmt::Debug for UiRenderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiRenderer")
            .field("dpi", &self.dpi)
            .field("cache", &self.cache)
            .field("fonts", &self.fonts)
            .finish_non_exhaustive()
    }
}

impl UiRenderer {
    /// Creates the renderer for `gpu`: a device context (grayscale text antialiasing) on the
    /// Direct2D device of `gpu`, shared with the glyph atlases, and the UI fonts (Geist, Segoe
    /// Fluent Icons).
    ///
    /// # Errors
    /// `RenderError::DeviceLost` if the device is gone; `RenderError::Hresult` if a Direct2D or
    /// DirectWrite call fails.
    pub fn new(gpu: &Gpu, text: &TextSystem) -> Result<UiRenderer, RenderError> {
        gpu.check_device()?;
        let d2d = gpu.d2d()?;
        let white = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        // SAFETY: plain creation calls on the live Direct2D device and its new context; the
        // colour outlives the call.
        let (ctx, brush) = unsafe {
            let ctx = d2d
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .map_err(map_err)?;
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = ctx
                .CreateSolidColorBrush(&raw const white, None)
                .map_err(map_err)?;
            (ctx, brush)
        };
        Ok(UiRenderer {
            device: gpu.device().clone(),
            _d2d: d2d,
            ctx,
            brush,
            dpi: 96,
            logos: LogoAtlas::new(),
            cache: LayoutCache::new(CACHE_CAPACITY),
            fonts: UiFonts::new(text)?,
        })
    }

    /// Sets the DPI the canvas is drawn at (`draw` also sets it). A DPI of 0 or above 960 is
    /// ignored. Text layouts are in DIPs and stay cached across DPI changes.
    pub fn set_dpi(&mut self, dpi: u32) {
        if (1..=MAX_DPI).contains(&dpi) {
            if dpi != self.dpi {
                // Logos are rasterised per pixel size: the old sizes are not asked for again.
                self.logos.invalidate();
            }
            self.dpi = dpi;
        }
    }

    /// Runs `f` on a canvas over `target` at `dpi`, between one `BeginDraw` and `EndDraw`. The
    /// target is not cleared: the canvas draws on top of what is there (the grid).
    ///
    /// # Errors
    /// `RenderError::DeviceLost` if the device is gone or Direct2D asks for the target to be
    /// recreated (`D2DERR_RECREATE_TARGET`); `RenderError::Hresult(E_INVALIDARG)` if `gpu` is
    /// not the device of the renderer or of `target`, if `target` has no view (a `Surface` after
    /// a failed resize) or if `dpi` is 0 or above 960 (nothing is drawn);
    /// `RenderError::Hresult` if a Direct2D call fails.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        target: &dyn RenderTarget,
        dpi: u32,
        f: impl FnOnce(&mut dyn Canvas),
    ) -> Result<(), RenderError> {
        gpu.check_device()?;
        ensure_same_device(&self.device, gpu)?;
        if !(1..=MAX_DPI).contains(&dpi) {
            return Err(invalid_arg());
        }
        self.set_dpi(dpi);
        let bitmap = target.ui_bitmap(gpu, &self.ctx)?;
        #[expect(
            clippy::cast_precision_loss,
            reason = "DPI values are at most 960, far below 2^24"
        )]
        let dpi = self.dpi as f32;
        // SAFETY: the bitmap was created by a context of this renderer's Direct2D device (the
        // target checks that and the D3D device); selecting it and setting the DPI and the
        // identity transform are plain state calls outside a draw.
        unsafe {
            self.ctx.SetTarget(&bitmap);
            self.ctx.SetDpi(dpi, dpi);
            set_transform(&self.ctx, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            self.ctx.BeginDraw();
        }
        // Ends the draw and deselects the bitmap even if `f` panics, so the context never keeps
        // a reference to the back buffer.
        let scope = DrawScope { ctx: &self.ctx };
        let mut canvas = D2dCanvas {
            ctx: &self.ctx,
            brush: &self.brush,
            fonts: &self.fonts,
            cache: &mut self.cache,
            logos: &mut self.logos,
            scale: dpi / 96.0,
        };
        f(&mut canvas);
        scope.end().map_err(|err| map_d2d_error(&err, "UI drawing"))
    }

    /// Number of logos rasterised in the atlas (test hook).
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn logos_len(&self) -> usize {
        self.logos.len()
    }

    /// Number of cached text layouts (test hook).
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }
}

/// Ends a Direct2D draw and deselects the target when finished or dropped.
struct DrawScope<'a> {
    ctx: &'a ID2D1DeviceContext,
}

impl DrawScope<'_> {
    fn end(self) -> windows::core::Result<()> {
        let ctx = self.ctx;
        std::mem::forget(self);
        finish(ctx)
    }
}

impl Drop for DrawScope<'_> {
    fn drop(&mut self) {
        // Only reached when the drawing closure panicked: the error is moot.
        let _ = finish(self.ctx);
    }
}

fn finish(ctx: &ID2D1DeviceContext) -> windows::core::Result<()> {
    // SAFETY: `ctx` is between `BeginDraw` and `EndDraw` (see `UiRenderer::draw`); deselecting
    // the target afterwards is a plain state call.
    unsafe {
        let ended = ctx.EndDraw(None, None);
        ctx.SetTarget(None);
        ended
    }
}

/// Sets the world transform `[m11, m12, m21, m22, dx, dy]` (in DIPs).
///
/// # Safety
/// Plain state call; `ctx` is a live device context.
#[expect(
    clippy::default_trait_access,
    reason = "`windows` does not re-export `windows_numerics::Matrix3x2`, so it cannot be named"
)]
unsafe fn set_transform(ctx: &ID2D1DeviceContext, m: [f32; 6]) {
    let mut t = Default::default();
    // SAFETY: the out-pointer refers to a live local; the transform is then fully overwritten.
    unsafe {
        ctx.GetTransform(&raw mut t);
        t.M11 = m[0];
        t.M12 = m[1];
        t.M21 = m[2];
        t.M22 = m[3];
        t.M31 = m[4];
        t.M32 = m[5];
        ctx.SetTransform(&raw const t);
    }
}

#[cfg(test)]
mod tests;
