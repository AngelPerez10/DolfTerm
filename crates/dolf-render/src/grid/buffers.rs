//! The buffers of the pipeline and how they are filled.

use windows::Win32::Foundation::E_POINTER;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_BUFFER_DESC, D3D11_CPU_ACCESS_WRITE, D3D11_MAP_WRITE_DISCARD,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, D3D11_USAGE_DYNAMIC,
    ID3D11Buffer, ID3D11Device, ID3D11ShaderResourceView,
};

use super::GridRenderer;
use super::records::RECORD_BYTES;
use crate::RenderError;
use crate::color_atlas::ColorAtlas;
use crate::gpu::{Gpu, hresult_bits, map_err};
use crate::target::{flag_bits, invalid_arg};

/// Size of the `GridConstants` buffer (`shaders/grid.hlsl`): four `float4`.
pub(super) const CONSTANTS_BYTES: u32 = 64;

/// Smallest cell buffer allocated, in records.
const MIN_RECORDS: usize = 256;

/// The structured buffer of cell records and its view.
pub(super) struct CellBuffer {
    pub(super) buffer: ID3D11Buffer,
    view: ID3D11ShaderResourceView,
    pub(super) capacity: usize,
}

impl CellBuffer {
    /// The buffer's size in bytes (`ByteWidth`).
    pub(super) fn bytes(&self) -> usize {
        self.capacity * RECORD_BYTES as usize
    }
}

pub(super) fn create_cell_buffer(
    device: &ID3D11Device,
    records: usize,
) -> Result<CellBuffer, RenderError> {
    let bytes = u32::try_from(records)
        .ok()
        .and_then(|n| n.checked_mul(RECORD_BYTES))
        .ok_or_else(invalid_arg)?;
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: bytes,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: flag_bits(D3D11_BIND_SHADER_RESOURCE.0),
        CPUAccessFlags: flag_bits(D3D11_CPU_ACCESS_WRITE.0),
        MiscFlags: flag_bits(D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0),
        StructureByteStride: RECORD_BYTES,
    };
    let (mut buffer, mut view) = (None, None);
    // SAFETY: `desc` describes a dynamic structured buffer with no initial data; a null view
    // descriptor covers every element of it. The out-pointers refer to live locals.
    let buffer = unsafe {
        device
            .CreateBuffer(&raw const desc, None, Some(&raw mut buffer))
            .map_err(map_err)?;
        let buffer: ID3D11Buffer = buffer.ok_or(RenderError::Hresult(hresult_bits(E_POINTER)))?;
        device
            .CreateShaderResourceView(&buffer, None, Some(&raw mut view))
            .map_err(map_err)?;
        buffer
    };
    tracing::debug!(records, bytes, "grid cell buffer created");
    Ok(CellBuffer {
        buffer,
        view: view.ok_or(RenderError::Hresult(hresult_bits(E_POINTER)))?,
        capacity: records,
    })
}

/// Maps the dynamic buffer `buffer` of `capacity` bytes (its `ByteWidth`) with `WRITE_DISCARD`
/// and copies `data` to its start.
///
/// `T` is plain data without padding (`u32`, `f32`). Data larger than the buffer is a bug of
/// the caller: it asserts in debug builds and is refused with `E_INVALIDARG` otherwise, never
/// written past the mapping.
pub(super) fn write_discard<T: Copy>(
    gpu: &Gpu,
    buffer: &ID3D11Buffer,
    capacity: usize,
    data: &[T],
) -> Result<(), RenderError> {
    let len = std::mem::size_of_val(data);
    debug_assert!(
        len <= capacity,
        "write_discard: {len} bytes into a buffer of {capacity}"
    );
    if len > capacity {
        return Err(invalid_arg());
    }
    let ctx = gpu.context();
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the buffer is DYNAMIC with CPU write access and belongs to this device, so a
    // WRITE_DISCARD mapping of subresource 0 is valid; while mapped, `pData` points to
    // `capacity >= size_of_val(data)` writable bytes (checked above; `capacity` is the
    // buffer's ByteWidth) that do not overlap `data`.
    unsafe {
        ctx.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&raw mut mapped))
            .map_err(map_err)?;
        std::ptr::copy_nonoverlapping(data.as_ptr().cast::<u8>(), mapped.pData.cast::<u8>(), len);
        ctx.Unmap(buffer, 0);
    }
    Ok(())
}

impl GridRenderer {
    /// Uploads `self.records` into a buffer of at least `capacity` records (grown as needed).
    pub(super) fn upload_records(
        &mut self,
        gpu: &Gpu,
        capacity: usize,
    ) -> Result<ID3D11ShaderResourceView, RenderError> {
        let needed = capacity.max(self.records.len());
        if self.cells.as_ref().is_none_or(|c| c.capacity < needed) {
            self.cells = None;
            self.cells = Some(create_cell_buffer(
                &self.device,
                needed.next_power_of_two().max(MIN_RECORDS),
            )?);
        }
        let cells = self.cells.as_ref().ok_or_else(invalid_arg)?;
        write_discard(
            gpu,
            &cells.buffer,
            cells.bytes(),
            self.records.as_flattened(),
        )?;
        Ok(cells.view.clone())
    }

    /// `GridConstants` (`shaders/grid.hlsl`); every position is a whole number of pixels.
    pub(super) fn constants(
        &self,
        origin_px: (f32, f32),
        (width, height): (u32, u32),
    ) -> [[f32; 4]; 4] {
        let m = self.metrics();
        let (atlas_w, atlas_h) = self.atlas.size_px();
        let (color_w, color_h) = self.color.as_ref().map_or((0, 0), ColorAtlas::size_px);
        #[expect(
            clippy::cast_precision_loss,
            reason = "target and atlas sizes are far below 2^24"
        )]
        [
            [
                m.width_px.round(),
                m.height_px.round(),
                origin_px.0.round(),
                origin_px.1.round(),
            ],
            [width as f32, height as f32, atlas_w as f32, atlas_h as f32],
            [
                m.underline_y_px.round(),
                m.underline_h_px.round(),
                m.strike_y_px.round(),
                0.0,
            ],
            [color_w as f32, color_h as f32, 0.0, 0.0],
        ]
    }
}
