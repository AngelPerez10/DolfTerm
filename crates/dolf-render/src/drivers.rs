//! The drivers of the graphics adapters the app does not draw with.
//!
//! On a computer with two adapters, each display may belong to a different one. The first time
//! the window reaches a display of the other adapter, `ResizeBuffers` loads that adapter's
//! driver, on the window's thread: about 220 ms with the window stuck to the pointer (D119).
//! With the driver ready beforehand, loaded by another thread, it takes a fraction of that.

use windows::Win32::Foundation::{HMODULE, LUID};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_FLAG, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter1, IDXGIDevice, IDXGIFactory1,
};
use windows::core::Interface;

use crate::RenderError;
use crate::gpu::{Gpu, map_err};

/// Identifies a graphics adapter until the computer restarts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdapterId {
    high: i32,
    low: u32,
}

impl From<LUID> for AdapterId {
    fn from(luid: LUID) -> Self {
        Self {
            high: luid.HighPart,
            low: luid.LowPart,
        }
    }
}

impl Gpu {
    /// The adapter this device draws with.
    ///
    /// # Errors
    /// `RenderError::DeviceLost` or `RenderError::Hresult` if DXGI does not answer.
    pub fn adapter(&self) -> Result<AdapterId, RenderError> {
        // SAFETY: COM queries on the live device.
        let desc = unsafe {
            let device: IDXGIDevice = self.device().cast().map_err(map_err)?;
            let adapter = device.GetAdapter().map_err(map_err)?;
            adapter.GetDesc().map_err(map_err)?
        };
        Ok(desc.AdapterLuid.into())
    }
}

/// The drivers of the adapters the app does not draw with, loaded while this lives.
///
/// Only a live device keeps a driver ready: once dropped, the next `ResizeBuffers` on that
/// adapter's display pays the whole load again, unless the window is there by then.
#[derive(Debug)]
pub struct OtherDrivers {
    devices: Vec<ID3D11Device>,
}

impl OtherDrivers {
    /// Loads the driver of every adapter with a display, except `own` (loaded already) and the
    /// software ones. An adapter that fails is left out: its driver is then loaded when the
    /// window reaches its display, as without this call.
    ///
    /// It takes hundreds of milliseconds per adapter: call it from a thread of its own.
    ///
    /// # Errors
    /// `RenderError::Hresult` if the adapters cannot be listed.
    pub fn load(own: AdapterId) -> Result<OtherDrivers, RenderError> {
        // SAFETY: plain factory creation.
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }.map_err(map_err)?;
        let devices = (0..)
            // SAFETY: a call on a live factory; past the last adapter it fails.
            .map_while(|index| unsafe { factory.EnumAdapters1(index) }.ok())
            .filter(|adapter| drives_another_display(adapter, own))
            .filter_map(|adapter| create_device(&adapter))
            .collect();
        Ok(OtherDrivers { devices })
    }

    /// How many drivers were loaded: 0 on a computer with one adapter in use.
    #[must_use]
    pub fn count(&self) -> usize {
        self.devices.len()
    }
}

fn drives_another_display(adapter: &IDXGIAdapter1, own: AdapterId) -> bool {
    // SAFETY: plain queries on a live adapter; without displays `EnumOutputs` fails.
    let (desc, output) = unsafe { (adapter.GetDesc1(), adapter.EnumOutputs(0)) };
    let software = DXGI_ADAPTER_FLAG_SOFTWARE.0.cast_unsigned();
    desc.is_ok_and(|d| d.Flags & software == 0 && AdapterId::from(d.AdapterLuid) != own)
        && output.is_ok()
}

fn create_device(adapter: &IDXGIAdapter1) -> Option<ID3D11Device> {
    let mut device = None;
    // SAFETY: a live adapter (whose driver type must be UNKNOWN), no software module, and an
    // out-pointer to a live local; the other out-pointers are optional.
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_FLAG::default(),
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            None,
        )
    }
    .ok()?;
    device
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GpuPreference;

    #[test]
    fn the_adapter_in_use_is_not_loaded_again() {
        let gpu = Gpu::new(GpuPreference::Hardware).unwrap();
        let own = gpu.adapter().unwrap();
        let others = OtherDrivers::load(own).unwrap();
        for device in &others.devices {
            let device: IDXGIDevice = device.cast().unwrap();
            // SAFETY: plain queries on a live device.
            let desc = unsafe { device.GetAdapter().unwrap().GetDesc().unwrap() };
            assert_ne!(AdapterId::from(desc.AdapterLuid), own);
        }
    }

    #[test]
    fn a_device_always_reports_the_same_adapter() {
        let gpu = Gpu::new(GpuPreference::Warp).unwrap();
        assert_eq!(gpu.adapter().unwrap(), gpu.adapter().unwrap());
    }
}
