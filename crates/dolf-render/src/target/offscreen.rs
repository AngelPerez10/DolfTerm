//! A texture to draw on without a window (tests).

use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Graphics::Direct2D::{ID2D1Bitmap1, ID2D1DeviceContext};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11Device,
    ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::core::Interface;

use super::{
    RenderTarget, TARGET_FORMAT, UiBitmapCache, clear_color, create_rtv, ensure_same_device,
    invalid_arg, sealed,
};
use crate::RenderError;
use crate::gpu::{Gpu, hresult_bits, map_err};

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
