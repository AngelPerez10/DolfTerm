//! Render targets: the window swap chain (`Surface`) and an off-screen texture (`Offscreen`).
//!
//! Both use `DXGI_FORMAT_B8G8R8A8_UNORM` render target views: non-sRGB, as the grid shader
//! contract requires (`shaders/grid.hlsl`), and BGRA so Direct2D can draw into them.

use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{CloseHandle, E_INVALIDARG, E_POINTER, HANDLE, HWND};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_IGNORE, D2D1_PIXEL_FORMAT};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_CANNOT_DRAW, D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1,
    ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11Device,
    ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SCALING_NONE, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2,
    IDXGISurface, IDXGISwapChain2,
};
use windows::core::Interface;

use crate::RenderError;
use crate::gpu::{Gpu, hresult_bits, map_err, map_hresult};

/// Pixel format of every render target view of this crate (non-sRGB, see the module docs).
const TARGET_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM;

/// Swap chain flags; `ResizeBuffers` must be given the same ones the chain was created with.
const SWAP_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

/// Number of swap chain buffers (the flip model needs at least 2).
const BUFFER_COUNT: u32 = 2;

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

// ---------------------------------------------------------------------------------------------

/// An off-screen BGRA texture: the target of golden-image tests and benchmarks.
pub struct Offscreen {
    /// The device that created the texture; every call checks the caller's `Gpu` against it.
    device: ID3D11Device,
    texture: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
    ui_bitmap: UiBitmapCache,
    width: u32,
    height: u32,
}

impl std::fmt::Debug for Offscreen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Offscreen")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Offscreen {
    /// Creates a `width` x `height` render target texture.
    ///
    /// # Errors
    /// `RenderError::Hresult` for a zero or too large size or a failing device;
    /// `RenderError::DeviceLost` if the device is gone.
    pub fn new(gpu: &Gpu, width: u32, height: u32) -> Result<Offscreen, RenderError> {
        if width == 0 || height == 0 {
            return Err(invalid_arg());
        }
        let desc = texture_desc(width, height, false);
        let mut texture = None;
        // SAFETY: `desc` describes a plain 2D render target texture with no initial data; the
        // out-pointer refers to a live local.
        unsafe {
            gpu.device()
                .CreateTexture2D(&raw const desc, None, Some(&raw mut texture))
        }
        .map_err(map_err)?;
        let texture = texture.ok_or(RenderError::Hresult(hresult_bits(E_POINTER)))?;
        let rtv = create_rtv(gpu, &texture)?;
        Ok(Offscreen {
            device: gpu.device().clone(),
            texture,
            rtv,
            ui_bitmap: UiBitmapCache::default(),
            width,
            height,
        })
    }

    /// Fills the whole target with `rgb` (alpha 255).
    ///
    /// # Errors
    /// `RenderError::Hresult(E_INVALIDARG)` if `gpu` is not the device that created the target
    /// (no D3D call is made).
    pub fn clear(&self, gpu: &Gpu, rgb: dolf_term::Rgb) -> Result<(), RenderError> {
        ensure_same_device(&self.device, gpu)?;
        // SAFETY: the view belongs to this device (checked above); the colour array outlives
        // the call.
        unsafe {
            gpu.context()
                .ClearRenderTargetView(&self.rtv, &clear_color(rgb));
        }
        Ok(())
    }

    /// Copies the target back to the CPU: `width * height * 4` bytes, row-major, top row first,
    /// each pixel in R, G, B, A order.
    ///
    /// # Errors
    /// `RenderError::Hresult(E_INVALIDARG)` if `gpu` is not the device that created the target
    /// (no D3D call is made); `RenderError::DeviceLost` or `RenderError::Hresult` if the copy or
    /// the mapping fails.
    pub fn read_rgba(&self, gpu: &Gpu) -> Result<Vec<u8>, RenderError> {
        ensure_same_device(&self.device, gpu)?;
        read_texture_rgba(gpu, &self.texture, self.width, self.height)
    }
}

impl RenderTarget for Offscreen {
    fn size_px(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

impl sealed::Sealed for Offscreen {
    fn render_view(&self, gpu: &Gpu) -> Result<&ID3D11RenderTargetView, RenderError> {
        ensure_same_device(&self.device, gpu)?;
        Ok(&self.rtv)
    }

    fn ui_bitmap(&self, gpu: &Gpu, ctx: &ID2D1DeviceContext) -> Result<ID2D1Bitmap1, RenderError> {
        ensure_same_device(&self.device, gpu)?;
        self.ui_bitmap
            .get_or_create(ctx, || self.texture.cast().map_err(map_err))
    }
}

/// Copies a `width` x `height` `B8G8R8A8` texture of `gpu` back to the CPU: row-major, top row
/// first, each pixel in R, G, B, A order. The caller has checked that `texture` belongs to `gpu`.
pub(crate) fn read_texture_rgba(
    gpu: &Gpu,
    texture: &ID3D11Texture2D,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, RenderError> {
    let desc = texture_desc(width, height, true);
    let mut staging = None;
    // SAFETY: `desc` describes a CPU-readable staging copy of this texture; the out-pointer
    // refers to a live local.
    unsafe {
        gpu.device()
            .CreateTexture2D(&raw const desc, None, Some(&raw mut staging))
    }
    .map_err(map_err)?;
    let staging: ID3D11Texture2D = staging.ok_or(RenderError::Hresult(hresult_bits(E_POINTER)))?;
    let ctx = gpu.context();
    // SAFETY: both textures belong to this device (checked by the caller) and have the same size
    // and format.
    unsafe { ctx.CopyResource(&staging, texture) };

    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the staging texture was created with CPU read access; subresource 0 exists.
    unsafe { ctx.Map(&staging, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped)) }.map_err(map_err)?;

    let row_bytes = width as usize * 4;
    let height = height as usize;
    let pitch = mapped.RowPitch as usize;
    let mut out = Vec::with_capacity(row_bytes * height);
    for row in 0..height {
        // SAFETY: while mapped, `pData` points to `height` rows spaced `RowPitch` bytes
        // apart, each holding at least `width * 4` bytes of B8G8R8A8 pixels.
        let src = unsafe {
            std::slice::from_raw_parts(
                mapped.pData.cast::<u8>().cast_const().add(row * pitch),
                row_bytes,
            )
        };
        for &[b, g, r, a] in src.as_chunks::<4>().0 {
            out.extend_from_slice(&[r, g, b, a]);
        }
    }
    // SAFETY: matches the successful `Map` above; `src` slices are no longer used.
    unsafe { ctx.Unmap(&staging, 0) };
    Ok(out)
}

fn texture_desc(width: u32, height: u32, staging: bool) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: TARGET_FORMAT,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: if staging {
            D3D11_USAGE_STAGING
        } else {
            D3D11_USAGE_DEFAULT
        },
        BindFlags: if staging {
            0
        } else {
            flag_bits(D3D11_BIND_RENDER_TARGET.0)
        },
        CPUAccessFlags: if staging {
            flag_bits(D3D11_CPU_ACCESS_READ.0)
        } else {
            0
        },
        MiscFlags: 0,
    }
}

/// D3D11 flag enums are `i32` newtypes while the descriptor fields are `u32` bit sets.
pub(crate) fn flag_bits(flags: i32) -> u32 {
    u32::from_ne_bytes(flags.to_ne_bytes())
}

// ---------------------------------------------------------------------------------------------

/// The flip-model swap chain of a window.
pub struct Surface {
    /// The device that created the swap chain; every call checks the caller's `Gpu` against it.
    device: ID3D11Device,
    swap_chain: IDXGISwapChain2,
    rtv: Option<ID3D11RenderTargetView>,
    /// The UI renderer's Direct2D bitmap over buffer 0; cleared before `ResizeBuffers`.
    ui_bitmap: UiBitmapCache,
    waitable: HANDLE,
    width: u32,
    height: u32,
}

impl std::fmt::Debug for Surface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Surface")
            .field("width", &self.width)
            .field("height", &self.height)
            .finish_non_exhaustive()
    }
}

impl Surface {
    /// Creates a `FLIP_DISCARD` swap chain (2 buffers, `SCALING_NONE`, frame-latency waitable
    /// object, maximum frame latency 1) for the window `hwnd`.
    ///
    /// # Errors
    /// `RenderError::Hresult` if `hwnd` is not a valid window or the size is zero;
    /// `RenderError::DeviceLost` if the device is gone.
    pub fn for_window(
        gpu: &Gpu,
        hwnd: isize,
        width: u32,
        height: u32,
    ) -> Result<Surface, RenderError> {
        // A zero size would make DXGI take the size from the window, so `size_px` would lie.
        if width == 0 || height == 0 {
            return Err(invalid_arg());
        }
        let hwnd = HWND(hwnd as *mut c_void);
        // SAFETY: COM queries and getters on live objects of this device.
        let factory: IDXGIFactory2 = unsafe {
            let dxgi_device: IDXGIDevice = gpu.device().cast().map_err(map_err)?;
            let adapter = dxgi_device.GetAdapter().map_err(map_err)?;
            adapter.GetParent().map_err(map_err)?
        };
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: TARGET_FORMAT,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFER_COUNT,
            Scaling: DXGI_SCALING_NONE,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: flag_bits(SWAP_FLAGS.0),
        };
        // SAFETY: `desc` is fully initialised; DXGI validates `hwnd` and fails on an invalid one.
        let swap_chain: IDXGISwapChain2 = unsafe {
            let chain = factory
                .CreateSwapChainForHwnd(gpu.device(), hwnd, &raw const desc, None, None)
                .map_err(map_err)?;
            // DolfTerm handles full screen itself; DXGI must not toggle it on Alt+Enter.
            factory
                .MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER)
                .map_err(map_err)?;
            chain.cast().map_err(map_err)?
        };
        // SAFETY: the chain was created with FRAME_LATENCY_WAITABLE_OBJECT, which both calls
        // require; the returned handle is owned by us and closed in `Drop`.
        let waitable = unsafe {
            swap_chain.SetMaximumFrameLatency(1).map_err(map_err)?;
            swap_chain.GetFrameLatencyWaitableObject()
        };
        let mut surface = Surface {
            device: gpu.device().clone(),
            swap_chain,
            rtv: None,
            ui_bitmap: UiBitmapCache::default(),
            waitable,
            width,
            height,
        };
        surface.create_rtv(gpu)?;
        tracing::debug!(width, height, "swap chain created");
        Ok(surface)
    }

    fn create_rtv(&mut self, gpu: &Gpu) -> Result<(), RenderError> {
        // SAFETY: buffer 0 of a flip-model chain is always a valid 2D texture.
        let back: ID3D11Texture2D = unsafe { self.swap_chain.GetBuffer(0) }.map_err(map_err)?;
        self.rtv = Some(create_rtv(gpu, &back)?);
        Ok(())
    }

    /// Resizes the buffers to `width` x `height`. A zero dimension (minimised window) is a no-op:
    /// the surface keeps its previous size and `ResizeBuffers` is not called. A resize to the
    /// current size is also a no-op, unless an earlier failure left the surface without a render
    /// target view: then it rebuilds the buffers and the view.
    ///
    /// `size_px` always reports the size of the swap chain buffers: it only changes once
    /// `ResizeBuffers` succeeds.
    ///
    /// # Errors
    /// `RenderError::Hresult(E_INVALIDARG)` if `gpu` is not the device that created the surface
    /// (nothing is changed); `RenderError::DeviceLost` or `RenderError::Hresult` if
    /// `ResizeBuffers` or the new view fails. The surface then has no render target view until a
    /// later successful `resize`, which may be to the same size.
    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) -> Result<(), RenderError> {
        ensure_same_device(&self.device, gpu)?;
        if width == 0 || height == 0 {
            return Ok(());
        }
        if (width, height) == (self.width, self.height) && self.rtv.is_some() {
            return Ok(());
        }
        // Every reference to the back buffers must be released before `ResizeBuffers`: the view
        // and the UI renderer's Direct2D bitmap (the renderer itself keeps none between frames).
        self.rtv = None;
        self.ui_bitmap.clear();
        // SAFETY: unbinding render targets and flushing are always valid on the immediate
        // context of this device (checked above); afterwards no view of the old buffers is
        // alive, as `ResizeBuffers` requires.
        unsafe {
            gpu.context().OMSetRenderTargets(None, None);
            gpu.context().Flush();
            self.swap_chain.ResizeBuffers(
                BUFFER_COUNT,
                width,
                height,
                DXGI_FORMAT_UNKNOWN,
                SWAP_FLAGS,
            )
        }
        .map_err(map_err)?;
        // The buffers now have the new size, whether or not the view below can be created.
        self.width = width;
        self.height = height;
        self.create_rtv(gpu)
    }

    /// The frame-latency waitable object (a `HANDLE`): signalled when the swap chain can accept
    /// a new frame. Owned by the surface; valid until it is dropped.
    #[must_use]
    pub fn waitable(&self) -> isize {
        self.waitable.0 as isize
    }

    /// Presents the back buffer with vsync (`Present(1, 0)`).
    ///
    /// # Errors
    /// `RenderError::DeviceLost` if DXGI reports the device removed or reset;
    /// `RenderError::Hresult` for any other failure.
    pub fn present(&mut self) -> Result<(), RenderError> {
        // SAFETY: presenting a live swap chain; DXGI reports misuse through the HRESULT.
        let hr = unsafe { self.swap_chain.Present(1, DXGI_PRESENT(0)) };
        if hr.is_ok() {
            Ok(())
        } else {
            Err(map_hresult(hr))
        }
    }

    /// Whether the surface currently has a render target view (test hook).
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn has_target_view(&self) -> bool {
        self.rtv.is_some()
    }

    /// Drops the render target view, as a failed resize does (test hook).
    #[cfg(feature = "test-support")]
    pub fn simulate_lost_target_view(&mut self) {
        self.rtv = None;
    }
}

impl RenderTarget for Surface {
    fn size_px(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

impl sealed::Sealed for Surface {
    fn render_view(&self, gpu: &Gpu) -> Result<&ID3D11RenderTargetView, RenderError> {
        ensure_same_device(&self.device, gpu)?;
        self.rtv.as_ref().ok_or_else(invalid_arg)
    }

    fn ui_bitmap(&self, gpu: &Gpu, ctx: &ID2D1DeviceContext) -> Result<ID2D1Bitmap1, RenderError> {
        // No view means the buffers are not usable (a failed resize): refuse, like the grid.
        self.render_view(gpu)?;
        self.ui_bitmap.get_or_create(ctx, || {
            // SAFETY: buffer 0 of a flip-model chain is always a valid 2D texture; in D3D11 it
            // always designates the current back buffer, so the bitmap stays valid across
            // `Present` until the buffers are resized.
            unsafe { self.swap_chain.GetBuffer(0) }.map_err(map_err)
        })
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        if !self.waitable.is_invalid() {
            // SAFETY: the handle came from `GetFrameLatencyWaitableObject`, which transfers
            // ownership to the caller, and is closed exactly once here.
            let _ = unsafe { CloseHandle(self.waitable) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::clear_color;
    use dolf_term::Rgb;

    #[test]
    fn clear_color_is_normalised_and_opaque() {
        assert_eq!(
            clear_color(Rgb {
                r: 0,
                g: 255,
                b: 51
            }),
            [0.0, 1.0, 0.2, 1.0]
        );
    }
}
