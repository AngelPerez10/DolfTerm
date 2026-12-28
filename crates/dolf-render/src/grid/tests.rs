use super::buffers::create_cell_buffer;
use super::*;
use crate::GpuPreference;

#[test]
fn write_discard_fills_a_buffer_that_fits() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let cells = create_cell_buffer(gpu.device(), 2).unwrap();
    let records: [Record; 2] = [[1, 2, 3, 4], [5, 6, 7, 8]];
    write_discard(&gpu, &cells.buffer, cells.bytes(), records.as_flattened()).unwrap();
}

#[test]
#[cfg_attr(debug_assertions, should_panic(expected = "write_discard"))]
fn write_discard_refuses_data_larger_than_the_buffer() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let cells = create_cell_buffer(gpu.device(), 1).unwrap();
    let records: [Record; 2] = [[1, 2, 3, 4], [5, 6, 7, 8]];
    // Release builds report it instead of writing past the mapping.
    let result = write_discard(&gpu, &cells.buffer, cells.bytes(), records.as_flattened());
    assert!(matches!(result, Err(RenderError::Hresult(_))), "{result:?}");
}
