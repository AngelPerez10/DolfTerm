//! Test helpers (feature `test-support`): PNG files through WIC and tolerant image comparison.
//!
//! Images are tightly packed RGBA8 (straight alpha), row-major, top row first: the layout
//! returned by `Offscreen::read_rgba`.

use std::path::Path;

use windows::Win32::Foundation::{E_INVALIDARG, GENERIC_READ, GENERIC_WRITE, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{GUID, HSTRING};

use crate::RenderError;
use crate::gpu::{hresult_bits, map_err};

/// Keeps COM initialised on this thread for the lifetime of a WIC call.
struct ComScope {
    uninit: bool,
}

impl ComScope {
    fn enter() -> Result<ComScope, RenderError> {
        // SAFETY: no reserved pointer; balanced by `CoUninitialize` in `Drop` when it succeeds.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == RPC_E_CHANGED_MODE {
            // The thread is already an STA: COM is usable, and that apartment is not ours.
            return Ok(ComScope { uninit: false });
        }
        hr.ok().map_err(map_err)?;
        Ok(ComScope { uninit: true })
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.uninit {
            // SAFETY: balances the successful `CoInitializeEx` of `enter` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

fn wic_factory() -> Result<IWICImagingFactory, RenderError> {
    // SAFETY: COM is initialised by the caller's `ComScope`; the CLSID is the WIC factory.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
        .map_err(map_err)
}

fn invalid_arg() -> RenderError {
    RenderError::Hresult(hresult_bits(E_INVALIDARG))
}

fn byte_len(width: u32, height: u32) -> Option<usize> {
    (width as usize)
        .checked_mul(height as usize)?
        .checked_mul(4)
}

/// Swaps channels 0 and 2 of every pixel (RGBA <-> BGRA).
fn swap_red_blue(pixels: &mut [u8]) {
    for px in pixels.as_chunks_mut::<4>().0 {
        px.swap(0, 2);
    }
}

/// Writes a `width` x `height` RGBA8 image to `path` as PNG (overwriting it).
///
/// # Errors
/// `RenderError::Hresult` if `rgba` does not hold exactly `width * height * 4` bytes or a WIC call
/// fails.
pub fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), RenderError> {
    if width == 0 || height == 0 || byte_len(width, height) != Some(rgba.len()) {
        return Err(invalid_arg());
    }
    let stride = width.checked_mul(4).ok_or_else(invalid_arg)?;
    let mut bgra = rgba.to_vec();
    swap_red_blue(&mut bgra);

    let _com = ComScope::enter()?;
    let factory = wic_factory()?;
    let wide_path = HSTRING::from(path);
    // SAFETY: WIC calls on live objects; every pointer argument refers to a live local and
    // `bgra` holds `height` rows of `stride` bytes, as checked above.
    unsafe {
        let stream = factory.CreateStream().map_err(map_err)?;
        stream
            .InitializeFromFilename(&wide_path, GENERIC_WRITE.0)
            .map_err(map_err)?;
        let encoder = factory
            .CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())
            .map_err(map_err)?;
        encoder
            .Initialize(&stream, WICBitmapEncoderNoCache)
            .map_err(map_err)?;
        let mut frame = None;
        let mut props = None;
        encoder
            .CreateNewFrame(&raw mut frame, &raw mut props)
            .map_err(map_err)?;
        let frame = frame.ok_or_else(invalid_arg)?;
        frame.Initialize(props.as_ref()).map_err(map_err)?;
        frame.SetSize(width, height).map_err(map_err)?;
        let mut format: GUID = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&raw mut format).map_err(map_err)?;
        if format != GUID_WICPixelFormat32bppBGRA {
            // The PNG encoder always accepts 32bpp BGRA; anything else would need conversion.
            return Err(invalid_arg());
        }
        frame.WritePixels(height, stride, &bgra).map_err(map_err)?;
        frame.Commit().map_err(map_err)?;
        encoder.Commit().map_err(map_err)?;
    }
    Ok(())
}

/// Reads a PNG (any pixel format WIC can convert) as `(width, height, rgba)`.
///
/// # Errors
/// `RenderError::Hresult` if the file cannot be opened or decoded.
pub fn read_png(path: &Path) -> Result<(u32, u32, Vec<u8>), RenderError> {
    let _com = ComScope::enter()?;
    let factory = wic_factory()?;
    let wide_path = HSTRING::from(path);
    let (mut width, mut height) = (0_u32, 0_u32);
    // SAFETY: WIC calls on live objects; the size out-pointers refer to live locals.
    let converter = unsafe {
        let decoder = factory
            .CreateDecoderFromFilename(
                &wide_path,
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(map_err)?;
        let frame = decoder.GetFrame(0).map_err(map_err)?;
        let converter = factory.CreateFormatConverter().map_err(map_err)?;
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(map_err)?;
        converter
            .GetSize(&raw mut width, &raw mut height)
            .map_err(map_err)?;
        converter
    };
    let len = byte_len(width, height).ok_or_else(invalid_arg)?;
    let stride = width.checked_mul(4).ok_or_else(invalid_arg)?;
    let mut pixels = vec![0_u8; len];
    // SAFETY: a null rectangle copies the whole image; `pixels` holds `height` rows of `stride`
    // bytes, exactly what a 32bpp image of this size needs.
    unsafe { converter.CopyPixels(std::ptr::null(), stride, &mut pixels) }.map_err(map_err)?;
    swap_red_blue(&mut pixels);
    Ok((width, height, pixels))
}

/// Compares two RGBA8 images of the same layout. A pixel is *bad* when any channel differs by
/// more than `tolerance`; the images match when there are at most `max_bad_pixels` bad pixels.
/// Images of different lengths (or not a whole number of pixels) never match.
#[must_use]
pub fn images_match(a: &[u8], b: &[u8], tolerance: u8, max_bad_pixels: usize) -> bool {
    if a.len() != b.len() || !a.len().is_multiple_of(4) {
        return false;
    }
    let bad = a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(pa, pb)| {
            pa.iter()
                .zip(pb.iter())
                .any(|(x, y)| x.abs_diff(*y) > tolerance)
        })
        .count();
    bad <= max_bad_pixels
}
