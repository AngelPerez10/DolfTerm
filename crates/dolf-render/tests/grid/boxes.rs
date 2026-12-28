//! Hand-drawn box and block glyphs on the grid.

use dolf_render::{FontSpec, Gpu, GpuPreference, GridRenderer, TextSystem};
use dolf_term::CellFlags;

use super::golden::check_golden;
use super::support::{cell_px, draw, frame_without_cursor, pixels_off, renderer_at};

// Box drawing and block elements (U+2500..U+259F) are drawn by hand, not by the font, so that
// neighbouring cells tile without seams.

/// Claude Code's block-art mascot, as it prints it (three rows).
const MASCOT: [&str; 3] = [" ▐▛███▜▌", "▝▜█████▛▘", "  ▘▘ ▝▝"];

#[test]
fn golden_box_drawing() {
    let text = format!(
        "{}\r\n{}\r\n{}\r\n╭──╮\r\n│ab│\r\n╰──╯\r\n░▒▓█\r\n\x1b[7m█▀▄▌▐\x1b[0m",
        MASCOT[0], MASCOT[1], MASCOT[2]
    );
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    for (dpi, name) in [(96, "box_drawing"), (144, "box_drawing_144")] {
        let mut r = renderer_at(&gpu, dpi);
        let frame = frame_without_cursor(12, 8, text.as_bytes());
        check_golden(name, &draw(&gpu, &mut r, &frame, true));
    }
}

#[test]
fn full_blocks_leave_no_seam() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let frame = frame_without_cursor(6, 4, "\x1b[97m████\r\n████\r\n████".as_bytes());
    // The scales Windows offers (100 % to 200 %). At 168 and 192 DPI the font's own '█' leaves a
    // seam between neighbouring cells; only the hand-drawn tile fills the cell at every scale.
    for dpi in [96, 120, 144, 168, 192] {
        let mut r = renderer_at(&gpu, dpi);
        let img = draw(&gpu, &mut r, &frame, true);
        let off = pixels_off(&r, &img, 0..4, 0..3, [0xff, 0xff, 0xff]);
        assert!(
            off.is_empty(),
            "dpi {dpi}: {} pixels not white, first {:?}",
            off.len(),
            &off[..off.len().min(8)]
        );
        // Nothing leaks into the cells right of and below the blocks.
        assert!(
            pixels_off(&r, &img, 4..6, 0..4, [0, 0, 0]).is_empty(),
            "dpi {dpi}"
        );
        assert!(
            pixels_off(&r, &img, 0..4, 3..4, [0, 0, 0]).is_empty(),
            "dpi {dpi}"
        );
    }
}

#[test]
fn box_glyph_fills_the_slot_the_shader_samples() {
    // Font sizes between whole pixels. `cell_metrics` snaps every metric to whole pixels (the
    // shader requires it), so the atlas tile is cut in the same whole-pixel cells the shader
    // samples; a box glyph must fill that tile exactly, whatever the font's own outline does.
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let text = TextSystem::new().unwrap();
    for size_px in [13.3, 15.7, 17.45] {
        let font = FontSpec {
            size_px,
            ..FontSpec::terminal(96)
        };
        let m = text.cell_metrics(&font).unwrap();
        assert_eq!((m.width_px.fract(), m.height_px.fract()), (0.0, 0.0));
        let mut r = GridRenderer::new(&gpu, &text, font).unwrap();
        let frame = frame_without_cursor(7, 1, "\x1b[97m█████".as_bytes());
        let img = draw(&gpu, &mut r, &frame, true);
        let off = pixels_off(&r, &img, 0..5, 0..1, [0xff, 0xff, 0xff]);
        assert!(
            off.is_empty(),
            "size {size_px}: {} pixels not white, first {:?}",
            off.len(),
            &off[..off.len().min(8)]
        );
        assert!(
            pixels_off(&r, &img, 5..7, 0..1, [0, 0, 0]).is_empty(),
            "size {size_px}"
        );
    }
}

#[test]
fn box_glyph_styles_share_one_atlas_slot() {
    // A one-cell atlas: '█' normal, bold, italic and bold italic in one frame. The four share
    // one tile, so all of them are drawn; a tile per style would not fit and leave cells empty.
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = GridRenderer::with_atlas_capacity(
        &gpu,
        &TextSystem::new().unwrap(),
        FontSpec::terminal(96),
        1,
    )
    .unwrap();
    let frame = frame_without_cursor(5, 1, "\x1b[97m█\x1b[1m█\x1b[3m█\x1b[22m█".as_bytes());
    let img = draw(&gpu, &mut r, &frame, true);
    for col in 0..4 {
        let off = pixels_off(&r, &img, col..col + 1, 0..1, [0xff, 0xff, 0xff]);
        assert!(
            off.is_empty(),
            "column {col}: {} pixels not white",
            off.len()
        );
    }
}

#[test]
fn styles_and_wide_keys_draw_the_same_shape() {
    // '█' normal (column 0), bold (1) and italic (2); a wide '▀' in columns 4-5.
    let mut frame =
        frame_without_cursor(8, 1, "\x1b[97m█\x1b[1m█\x1b[22;3m█\x1b[23m ▀ ".as_bytes());
    frame.cells[4].flags = frame.cells[4].flags | CellFlags::WIDE;
    frame.cells[5].flags = frame.cells[5].flags | CellFlags::WIDE_SPACER;
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    // 168 DPI (175 %): the font's own '█', in every style, leaves a seam at this size.
    let mut r = renderer_at(&gpu, 168);
    let img = draw(&gpu, &mut r, &frame, true);
    let white = [0xff, 0xff, 0xff];
    for col in 0..3 {
        let off = pixels_off(&r, &img, col..col + 1, 0..1, white);
        assert!(
            off.is_empty(),
            "column {col}: {} pixels not white",
            off.len()
        );
    }
    // The wide upper half block fills the top half of both cells and nothing below it.
    let (cw, ch) = cell_px(&r);
    let off = pixels_off(&r, &img, 4..6, 0..1, white);
    let top: Vec<_> = off.iter().filter(|&&(_, y)| y < ch / 2).collect();
    assert!(
        top.is_empty(),
        "top half not full: {:?}",
        &top[..top.len().min(8)]
    );
    let bottom = usize::try_from(2 * cw * (ch - ch / 2)).unwrap();
    assert_eq!(off.len(), bottom, "bottom half not empty");
}
