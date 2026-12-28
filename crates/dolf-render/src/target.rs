//! Render targets: the window swap chain (`Surface`) and an off-screen texture (`Offscreen`).
//!
//! Both use `DXGI_FORMAT_B8G8R8A8_UNORM` render target views: non-sRGB, as the grid shader
//! contract requires (`shaders/grid.hlsl`), and BGRA so Direct2D can draw into them.

mod offscreen;
mod surface;

use std::cell::RefCell;
use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{E_INVALIDARG, E_POINTER};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext,
};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM};
use windows::Win32::Graphics::Dxgi::IDXGISurface;

use crate::RenderError;
use crate::gpu::{Gpu, hresult_bits, map_err};

pub use offscreen::Offscreen;
pub(crate) use offscreen::flag_bits;
#[cfg(feature = "test-support")]
pub(crate) use offscreen::read_texture_rgba;
pub use surface::Surface;

/// Pixel format of every render target view of this crate (non-sRGB, see the module docs).
const TARGET_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

/// Something the renderer can draw into: `Offscreen` or `Surface` (the trait is sealed).
pub trait RenderTarget: sealed::Sealed {
    /// Size of the target in physical pixels.
    fn size_px(&self) -> (u32, u32);
}

pub(crate) mod sealed {
    use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1DeviceContext};
    use windows::Win32::Graphics::Direct3D11::ID3D11RenderTargetView;

    use crate::{Gpu, RenderError};

    /// Crate-private half of `RenderTarget`: the view the grid renderer draws into. Being in a
    /// private module, it cannot be named, so only this crate can implement `RenderTarget`.
    pub trait Sealed {
        /// The render target view of this target, for `gpu`.
        ///
        /// # Errors
        /// `RenderError::Hresult(E_INVALIDARG)` if `gpu` is not the device that created the
        /// target, or if the target has no view (a `Surface` after a failed resize).
        fn render_view(&self, gpu: &Gpu) -> Result<&ID3D11RenderTargetView, RenderError>;

        /// The Direct2D bitmap over the same texture, for a device context `ctx` of a Direct2D
        /// device on `gpu` (the UI renderer's). Created on first use and cached by the target
        /// until its buffers change (`Surface::resize`), so the UI renderer itself never keeps
        /// a reference to the back buffer between frames.
        ///
        /// # Errors
        /// As `render_view`; `RenderError::DeviceLost` or `RenderError::Hresult` if the bitmap
        /// cannot be created.
        fn ui_bitmap(
            &self,
            gpu: &Gpu,
            ctx: &ID2D1DeviceContext,
        ) -> Result<ID2D1Bitmap1, RenderError>;
    }
}

/// The Direct2D target bitmap of a render target (see `Sealed::ui_bitmap`), with the Direct2D
/// device it belongs to: a bitmap can only be drawn by contexts of that device.
///
/// Holding the bitmap holds a reference to the texture, so `Surface::resize` clears this cache
/// before `ResizeBuffers`. Single-threaded, like the immediate context the targets are used with.
#[derive(Default)]
struct UiBitmapCache(RefCell<Option<(ID2D1Device, ID2D1Bitmap1)>>);

impl UiBitmapCache {
    /// The cached bitmap if it belongs to the device of `ctx`, else a new one over `surface`
    /// (which replaces it in the cache).
    fn get_or_create(
        &self,
        ctx: &ID2D1DeviceContext,
        surface: impl FnOnce() -> Result<IDXGISurface, RenderError>,
    ) -> Result<ID2D1Bitmap1, RenderError> {
        // SAFETY: plain getter on a live context.
        let device: ID2D1Device = unsafe { ctx.GetDevice() }.map_err(map_err)?;
        if let Some((owner, bitmap)) = &*self.0.borrow()
            && *owner == device
        {
            return Ok(bitmap.clone());
        }
        let surface = surface()?;
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: TARGET_FORMAT,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            // The UI renderer sets the context's DPI after selecting the bitmap.
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            colorContext: ManuallyDrop::new(None),
        };
        // SAFETY: `surface` is a B8G8R8A8 render target texture of the D3D device under the
        // context's Direct2D device (checked by the callers through `ensure_same_device`).
        let bitmap = unsafe { ctx.CreateBitmapFromDxgiSurface(&surface, Some(&raw const props)) }
            .map_err(|err| crate::gpu::map_d2d_error(&err, "UI target bitmap creation"))?;
        *self.0.borrow_mut() = Some((device, bitmap.clone()));
        Ok(bitmap)
    }

    /// Drops the cached bitmap (and with it the reference to the texture).
    fn clear(&self) {
        self.0.borrow_mut().take();
    }
}

/// `E_INVALIDARG` as a `RenderError`: bad sizes and targets used with a foreign `Gpu`.
pub(crate) fn invalid_arg() -> RenderError {
    RenderError::Hresult(hresult_bits(E_INVALIDARG))
}

/// Fails unless `gpu` is the device that created a target. Mixing devices is undefined behaviour
/// in D3D11 and happens easily during device-loss recovery, when an old and a new `Gpu` coexist;
/// it is checked before any D3D call.
pub(crate) fn ensure_same_device(owner: &ID3D11Device, gpu: &Gpu) -> Result<(), RenderError> {
    if owner == gpu.device() {
        Ok(())
    } else {
        Err(invalid_arg())
    }
}

/// Converts an 8-bit colour to the normalised clear colour of a UNORM target (alpha 1).
pub(crate) fn clear_color(rgb: dolf_term::Rgb) -> [f32; 4] {
    [
        f32::from(rgb.r) / 255.0,
        f32::from(rgb.g) / 255.0,
        f32::from(rgb.b) / 255.0,
        1.0,
    ]
}

fn create_rtv(gpu: &Gpu, texture: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView, RenderError> {
    let mut rtv = None;
    // SAFETY: `texture` is a live texture of this device bound as a render target; a null
    // descriptor creates a view of mip 0 in the texture's own (UNORM) format.
    unsafe {
        gpu.device()
            .CreateRenderTargetView(texture, None, Some(&raw mut rtv))
    }
    .map_err(map_err)?;
    rtv.ok_or(RenderError::Hresult(hresult_bits(E_POINTER)))
}

#[cfg(test)]
mod tests;
