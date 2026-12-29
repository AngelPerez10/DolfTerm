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

#[test]
fn sparse_frames_upload_only_visible_records_and_grow_for_dense_output() {
    use crate::Offscreen;
    use dolf_term::{GridSize, Terminal, TerminalConfig};

    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut renderer =
        GridRenderer::new(&gpu, &TextSystem::new().unwrap(), FontSpec::terminal(96)).unwrap();
    let mut term = Terminal::new(GridSize::new(80, 24), &TerminalConfig::default());
    let target = Offscreen::new(&gpu, 800, 600).unwrap();
    let mut frame = RenderFrame::default();
    let mut draw = |renderer: &mut GridRenderer, term: &Terminal| {
        term.render_into(&mut frame);
        renderer
            .draw(&gpu, &target, &frame, (0.0, 0.0), true)
            .unwrap();
    };

    term.advance(b"\x1b[?25l");
    draw(&mut renderer, &term);
    assert_eq!(renderer.records, [] as [Record; 0]);
    assert!(renderer.cells.is_none());

    term.advance(b"\x1b[?25hA");
    draw(&mut renderer, &term);
    assert_eq!(renderer.records.len(), 2); // A and the block cursor on a space.
    let capacity = renderer.cells.as_ref().unwrap().capacity;
    assert!(capacity < 80 * 24);

    term.advance(b"\x1b[H\x1b[?25l");
    term.advance(&[b'X'; 80 * 24]);
    draw(&mut renderer, &term);
    assert_eq!(renderer.records.len(), 80 * 24);
    assert!(renderer.cells.as_ref().unwrap().capacity >= 80 * 24);

    term.advance(b"\x1b[2J");
    draw(&mut renderer, &term);
    assert_eq!(renderer.records, [] as [Record; 0]);
    let pixels = target.read_rgba(&gpu).unwrap();
    assert!(
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0, 0, 0, 255])
    );
}

#[test]
fn repeated_ascii_reuses_the_regular_face_but_keeps_styles_and_colours() {
    use dolf_term::{GridSize, Terminal, TerminalConfig};

    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut renderer =
        GridRenderer::new(&gpu, &TextSystem::new().unwrap(), FontSpec::terminal(96)).unwrap();
    let mut term = Terminal::new(GridSize::new(20, 2), &TerminalConfig::default());
    term.advance(b"\x1b[?25lA\x1b[1mA\x1b[0;3mA\x1b[0;32mA\x1b[4m \x1b[0;9m \x1b[0;41m ");
    let mut frame = RenderFrame::default();
    term.render_into(&mut frame);
    renderer.build_records(&gpu, &frame, true, true).unwrap();
    let records = &renderer.records;
    // Four glyphs and the underlined, struck and red spaces.
    assert_eq!(records.len(), 7);
    assert_ne!(records[0][0], records[1][0]);
    assert_ne!(records[0][0], records[2][0]);
    assert_eq!(records[0][0], records[3][0]);
    assert_ne!(records[0][1], records[3][1]);
}
