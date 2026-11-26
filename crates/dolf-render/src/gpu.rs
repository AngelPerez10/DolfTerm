//! The Direct3D 11 device shared by every render target, and the one Direct2D device on it.

use std::cell::{Cell, OnceCell};
use std::fmt;

use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, HMODULE, S_OK};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1CreateFactory, ID2D1Device, ID2D1Factory1,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL,
    D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
    DXGI_ERROR_DRIVER_INTERNAL_ERROR, IDXGIDevice,
};
use windows::core::Interface;

use crate::RenderError;

/// Which Direct3D driver to create.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuPreference {
    /// The default hardware adapter; falls back to WARP if it cannot be created.
    Hardware,
    /// The WARP software rasteriser (deterministic; used by tests and as a fallback).
    Warp,
}

/// A Direct3D 11 device (with BGRA support for Direct2D interop) and its immediate context.
///
/// Single-threaded: the immediate context is not thread-safe, so `Gpu` is `!Sync`.
///
/// It also owns the process's one Direct2D factory and device on this D3D device, created on
/// first use (`d2d`) and shared by every Direct2D user: the glyph atlas, the colour atlas and
/// the UI renderer, each with its own device context. A second factory and device cost about
/// a MiB of resident memory at idle (D49). After a device loss the app drops this `Gpu` with
/// everything created from it, so the users get the new device's Direct2D device.
pub struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    /// The shared Direct2D device, created by the first `d2d` call.
    d2d: OnceCell<ID2D1Device>,
    warp: bool,
    /// Set by `simulate_device_lost` (feature `test-support`); otherwise always `false`.
    lost: Cell<bool>,
}

impl fmt::Debug for Gpu {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gpu")
            .field("warp", &self.warp)
            .field("lost", &self.lost.get())
            .finish_non_exhaustive()
    }
}

impl Gpu {
    /// Creates the device. `Hardware` falls back to WARP (logged) when the hardware device fails.
    ///
    /// # Errors
    /// `RenderError::Hresult` if no device could be created.
    pub fn new(pref: GpuPreference) -> Result<Gpu, RenderError> {
        match pref {
            GpuPreference::Warp => Self::create(D3D_DRIVER_TYPE_WARP),
            GpuPreference::Hardware => Self::create(D3D_DRIVER_TYPE_HARDWARE).or_else(|err| {
                tracing::warn!(error = %err, "hardware D3D11 device unavailable; falling back to WARP");
                Self::create(D3D_DRIVER_TYPE_WARP)
            }),
        }
    }

    fn create(driver: D3D_DRIVER_TYPE) -> Result<Gpu, RenderError> {
        let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let mut device = None;
        let mut level = D3D_FEATURE_LEVEL::default();
        let mut context = None;
        // SAFETY: every out-pointer refers to a live local; no adapter and no software module are
        // passed, which is valid for the HARDWARE and WARP driver types.
        unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                Some(&raw mut level),
                Some(&raw mut context),
            )
        }
        .map_err(map_err)?;
        let (Some(device), Some(context)) = (device, context) else {
            return Err(RenderError::Hresult(hresult_bits(
                windows::Win32::Foundation::E_POINTER,
            )));
        };
        tracing::debug!(
            warp = driver == D3D_DRIVER_TYPE_WARP,
            feature_level = level.0,
            "D3D11 device created"
        );
        Ok(Gpu {
            device,
            context,
            d2d: OnceCell::new(),
            warp: driver == D3D_DRIVER_TYPE_WARP,
            lost: Cell::new(false),
        })
    }

    /// Whether this is the WARP software device.
    #[must_use]
    pub fn is_warp(&self) -> bool {
        self.warp
    }

    /// Reports whether the device is still usable.
    ///
    /// # Errors
    /// `RenderError::DeviceLost` if the device was removed or reset; the caller drops this `Gpu`
    /// and every target created from it, then creates new ones.
    pub fn check_device(&self) -> Result<(), RenderError> {
        if self.lost.get() {
            return Err(RenderError::DeviceLost);
        }
        // SAFETY: plain query on a live device.
        let removed = unsafe { self.device.GetDeviceRemovedReason() };
        match removed {
            Ok(()) => Ok(()),
            Err(err) => {
                tracing::warn!(hresult = hresult_bits(err.code()), "D3D11 device lost");
                Err(RenderError::DeviceLost)
            }
        }
    }

    /// Marks this device as lost, so `check_device` reports `RenderError::DeviceLost`.
    #[cfg(feature = "test-support")]
    pub fn simulate_device_lost(&self) {
        self.lost.set(true);
    }

    pub(crate) fn device(&self) -> &ID3D11Device {
        &self.device
    }

    pub(crate) fn context(&self) -> &ID3D11DeviceContext {
        &self.context
    }

    /// The Direct2D device on this D3D device (single-threaded factory), created by the first
    /// call; every later call returns the same device. Its users create their own device
    /// contexts on it.
    ///
    /// # Errors
    /// `RenderError::DeviceLost` or `RenderError::Hresult` if creating the factory or the
    /// device fails (a later call tries again).
    pub(crate) fn d2d(&self) -> Result<ID2D1Device, RenderError> {
        if let Some(d2d) = self.d2d.get() {
            return Ok(d2d.clone());
        }
        // SAFETY: plain factory creation and COM queries on the live D3D device.
        let d2d = unsafe {
            let factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).map_err(map_err)?;
            let dxgi_device: IDXGIDevice = self.device.cast().map_err(map_err)?;
            factory.CreateDevice(&dxgi_device).map_err(map_err)?
        };
        tracing::debug!("Direct2D device created");
        Ok(self.d2d.get_or_init(|| d2d).clone())
    }
}

/// The raw bits of an `HRESULT`, as stored in `RenderError::Hresult` and logged.
pub(crate) fn hresult_bits(hr: windows::core::HRESULT) -> u32 {
    u32::from_ne_bytes(hr.0.to_ne_bytes())
}

/// Maps a failed Direct3D/DXGI call: device removed, reset, hung or driver internal error become
/// `DeviceLost` (the device must be recreated); anything else is `Hresult`.
#[expect(
    clippy::needless_pass_by_value,
    reason = "by value so it can be passed directly to `Result::map_err`"
)]
pub(crate) fn map_err(err: windows::core::Error) -> RenderError {
    map_hresult(err.code())
}

/// Maps a failing `HRESULT` (see `map_err`).
pub(crate) fn map_hresult(hr: windows::core::HRESULT) -> RenderError {
    if [
        DXGI_ERROR_DEVICE_REMOVED,
        DXGI_ERROR_DEVICE_RESET,
        DXGI_ERROR_DEVICE_HUNG,
        DXGI_ERROR_DRIVER_INTERNAL_ERROR,
    ]
    .contains(&hr)
    {
        RenderError::DeviceLost
    } else {
        debug_assert_ne!(hr, S_OK);
        RenderError::Hresult(hresult_bits(hr))
    }
}

/// Maps a failed Direct2D call, logging its code with `what` (never any text being drawn):
/// `D2DERR_RECREATE_TARGET` means the device is gone (`DeviceLost`); anything else is mapped as
/// by `map_hresult`.
pub(crate) fn map_d2d_error(err: &windows::core::Error, what: &'static str) -> RenderError {
    let hr = err.code();
    tracing::warn!(hresult = hresult_bits(hr), what, "Direct2D call failed");
    map_d2d_hresult(hr)
}

/// The mapping of `map_d2d_error`, without logging.
fn map_d2d_hresult(hr: windows::core::HRESULT) -> RenderError {
    if hr == D2DERR_RECREATE_TARGET {
        RenderError::DeviceLost
    } else {
        map_hresult(hr)
    }
}

#[cfg(test)]
mod tests {
    use super::{hresult_bits, map_d2d_hresult, map_hresult};
    use crate::RenderError;
    use windows::Win32::Foundation::E_INVALIDARG;
    use windows::Win32::Graphics::Dxgi::{
        DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET,
        DXGI_ERROR_DRIVER_INTERNAL_ERROR,
    };

    #[test]
    fn device_removal_and_reset_map_to_device_lost() {
        assert!(matches!(
            map_hresult(DXGI_ERROR_DEVICE_REMOVED),
            RenderError::DeviceLost
        ));
        assert!(matches!(
            map_hresult(DXGI_ERROR_DEVICE_RESET),
            RenderError::DeviceLost
        ));
        assert!(matches!(
            map_hresult(E_INVALIDARG),
            RenderError::Hresult(0x8007_0057)
        ));
        assert!(matches!(
            map_hresult(DXGI_ERROR_DEVICE_HUNG),
            RenderError::DeviceLost
        ));
        assert!(matches!(
            map_hresult(DXGI_ERROR_DRIVER_INTERNAL_ERROR),
            RenderError::DeviceLost
        ));
        assert_eq!(hresult_bits(DXGI_ERROR_DEVICE_REMOVED), 0x887A_0005);
    }

    #[test]
    fn direct2d_device_is_created_once_and_shared() {
        use windows::core::Interface as _;
        let gpu = super::Gpu::new(super::GpuPreference::Warp).unwrap();
        let first = gpu.d2d().unwrap();
        let second = gpu.d2d().unwrap();
        assert_eq!(
            first.as_raw(),
            second.as_raw(),
            "a second Direct2D device was created"
        );
        // Another `Gpu` (as after a device loss) has its own.
        let other = super::Gpu::new(super::GpuPreference::Warp).unwrap();
        assert_ne!(other.d2d().unwrap().as_raw(), first.as_raw());
    }

    #[test]
    fn direct2d_recreate_target_maps_to_device_lost() {
        assert!(matches!(
            map_d2d_hresult(windows::Win32::Foundation::D2DERR_RECREATE_TARGET),
            RenderError::DeviceLost
        ));
        // Device removal reported through Direct2D is still a device loss.
        assert!(matches!(
            map_d2d_hresult(DXGI_ERROR_DEVICE_REMOVED),
            RenderError::DeviceLost
        ));
        assert!(matches!(
            map_d2d_hresult(E_INVALIDARG),
            RenderError::Hresult(0x8007_0057)
        ));
    }
}
