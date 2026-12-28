//! The swap chain of a window.

use std::ffi::c_void;

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1DeviceContext};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_MWA_NO_ALT_ENTER, DXGI_PRESENT, DXGI_SCALING_NONE, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIDevice, IDXGIFactory2,
    IDXGISwapChain2,
};
use windows::core::Interface;

use super::offscreen::flag_bits;
use super::{
    RenderTarget, TARGET_FORMAT, UiBitmapCache, create_rtv, ensure_same_device, invalid_arg, sealed,
};
use crate::RenderError;
use crate::gpu::{Gpu, map_err, map_hresult};

/// Swap chain flags; `ResizeBuffers` must be given the same ones the chain was created with.
const SWAP_FLAGS: DXGI_SWAP_CHAIN_FLAG = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT;

/// Number of swap chain buffers (the flip model needs at least 2).
const BUFFER_COUNT: u32 = 2;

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
