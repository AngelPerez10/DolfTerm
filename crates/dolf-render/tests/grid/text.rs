//! Text, its attributes and the renderer's own life.

use dolf_render::{FontSpec, Gpu, GpuPreference, GridRenderer, Offscreen, RenderError, TextSystem};
use dolf_term::{CellFlags, RenderFrame, Rgb};

use super::golden::{Image, check_golden};
use super::support::{
    MARGIN, cell_max, compare_reused_golden, draw, draw_at, frame_of, pixel, render, renderer,
    target_size,
};

pub(super) const PLAIN_TEXT: &[u8] = b"PS C:\\> echo hola";

#[test]
fn golden_plain_text() {
    check_golden("plain_text", &render(40, 3, PLAIN_TEXT, true));
}

#[test]
fn golden_colors_and_inverse() {
    check_golden(
        "colors_and_inverse",
        &render(
            40,
            3,
            b"\x1b[31mred \x1b[42mgreen-bg \x1b[7minverse\x1b[0m",
            true,
        ),
    );
}

/// Pixel rows of the cell (col, 0) that are entirely `color`, relative to the top of the cell.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "cell metrics are small whole positive pixel values"
)]
fn full_rows(r: &GridRenderer, img: &Image, col: u32, color: [u8; 4]) -> Vec<u32> {
    let m = r.metrics();
    let (cw, ch) = (m.width_px as u32, m.height_px as u32);
    let (x0, y0) = (MARGIN as u32 + col * cw, MARGIN as u32);
    (0..ch)
        .filter(|&dy| (x0..x0 + cw).all(|x| pixel(img, x, y0 + dy) == color))
        .collect()
}

#[test]
fn golden_bold_underline_strike() {
    // B in column 0, U in column 2, S in column 4.
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let frame = frame_of(40, 3, b"\x1b[1mB\x1b[0m \x1b[4mU\x1b[0m \x1b[9mS");
    let img = draw(&gpu, &mut r, &frame, true);
    check_golden("bold_underline_strike", &img);

    // The goldens' 0.5 % budget is larger than a 1 px bar, so check the bars themselves: a bar
    // fills whole pixel rows of its cell with the foreground, and no other row of the cell is
    // filled (no glyph row spans a whole cell).
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (underline_y, strike_y, bar) = (
        m.underline_y_px.round() as u32,
        m.strike_y_px.round() as u32,
        m.underline_h_px.round().max(1.0) as u32,
    );
    assert_ne!(underline_y, strike_y);
    let fg = [0xe5, 0xe5, 0xe5, 255];
    let rows = |from: u32| (from..from + bar).collect::<Vec<_>>();
    assert_eq!(full_rows(&r, &img, 2, fg), rows(underline_y), "U cell");
    assert_eq!(full_rows(&r, &img, 4, fg), rows(strike_y), "S cell");
    assert_eq!(full_rows(&r, &img, 0, fg), Vec::<u32>::new(), "B cell");
}

#[test]
fn fallback_and_wide_glyphs() {
    let frame = frame_of(20, 1, "日本語 😀 x".as_bytes());
    // Three wide CJK characters (columns 0-5), a space, a wide emoji (7-8), a space: 'x' is 10.
    let x_col = frame.row(0).iter().position(|c| c.ch == 'x');
    assert_eq!(x_col, Some(10));
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let img = draw(&gpu, &mut r, &frame, true);
    check_golden("fallback_and_wide", &img);
    // Both halves of every wide character are drawn (fallback fonts supply the glyphs).
    for col in [0, 1, 2, 3, 4, 5, 7, 8, 10] {
        assert!(cell_max(&r, &img, col, 0) > 100, "column {col} is empty");
    }
}

#[test]
fn set_font_rebuilds_metrics_at_new_size() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let text = TextSystem::new().unwrap();
    let mut r = GridRenderer::new(&gpu, &text, FontSpec::terminal(96)).unwrap();
    let small = r.metrics();
    r.set_font(&gpu, &text, FontSpec::terminal(144)).unwrap();
    let big = r.metrics();
    assert!(
        (big.width_px - small.width_px * 1.5).abs() <= 1.0,
        "{small:?} -> {big:?}"
    );
    assert!(
        (big.height_px - small.height_px * 1.5).abs() <= 1.0,
        "{small:?} -> {big:?}"
    );
    // The rebuilt atlas draws at the new size.
    let frame = frame_of(10, 1, b"x");
    let img = draw(&gpu, &mut r, &frame, false);
    assert!(cell_max(&r, &img, 0, 0) > 100);
}

#[test]
fn renderer_recovers_after_device_lost() {
    let frame = frame_of(40, 3, PLAIN_TEXT);
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let (w, h) = target_size(&r, &frame);
    let target = Offscreen::new(&gpu, w, h).unwrap();
    r.draw(&gpu, &target, &frame, (MARGIN, MARGIN), true)
        .unwrap();

    gpu.simulate_device_lost();
    assert!(matches!(
        r.draw(&gpu, &target, &frame, (MARGIN, MARGIN), true),
        Err(RenderError::DeviceLost)
    ));

    drop((target, r, gpu));
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    compare_reused_golden("plain_text", &draw(&gpu, &mut r, &frame, true));
}

#[test]
fn empty_frame_draws_black() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let target = Offscreen::new(&gpu, 32, 16).unwrap();
    // Start from a non-black target: draw must clear it.
    target.clear(&gpu, Rgb { r: 200, g: 0, b: 0 }).unwrap();
    r.draw(&gpu, &target, &RenderFrame::default(), (0.0, 0.0), true)
        .unwrap();
    let px = target.read_rgba(&gpu).unwrap();
    assert!(px.as_chunks::<4>().0.iter().all(|p| *p == [0, 0, 0, 255]));
}

#[test]
fn fractional_origin_is_snapped_to_whole_pixels() {
    // 10.4 and 9.6 both snap to 10: the image is the plain-text golden.
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let frame = frame_of(40, 3, PLAIN_TEXT);
    compare_reused_golden(
        "plain_text",
        &draw_at(&gpu, &mut r, &frame, (10.4, 9.6), true),
    );
}

#[test]
fn dim_text_is_drawn_at_reduced_intensity() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let img = draw(&gpu, &mut r, &frame_of(10, 1, b"X\x1b[2mX"), false);
    let (normal, dim) = (cell_max(&r, &img, 0, 0), cell_max(&r, &img, 1, 0));
    // Foreground #e5e5e5 (229) at 2/3 intensity is 153.
    assert!(normal >= 220, "normal {normal}");
    assert!(dim.abs_diff(153) <= 8, "dim {dim}");
}

#[test]
fn a_full_atlas_draws_the_cell_without_its_glyph() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = GridRenderer::with_atlas_capacity(
        &gpu,
        &TextSystem::new().unwrap(),
        FontSpec::terminal(96),
        2,
    )
    .unwrap();
    // Three distinct glyphs in one frame, two atlas cells: the frame still draws.
    let img = draw(&gpu, &mut r, &frame_of(10, 1, b"\x1b[4mabc"), false);
    assert!(cell_max(&r, &img, 0, 0) > 100);
    assert!(cell_max(&r, &img, 1, 0) > 100);
    // The third cell has no glyph but keeps its underline.
    assert!(cell_max(&r, &img, 2, 0) > 100);
}

#[test]
fn draw_rejects_a_foreign_gpu() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let other = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let target = Offscreen::new(&other, 8, 8).unwrap();
    let frame = frame_of(2, 1, b"x");
    assert!(matches!(
        r.draw(&gpu, &target, &frame, (0.0, 0.0), true),
        Err(RenderError::Hresult(0x8007_0057))
    ));
    assert!(matches!(
        r.draw(&other, &target, &frame, (0.0, 0.0), true),
        Err(RenderError::Hresult(0x8007_0057))
    ));
}

#[test]
fn color_atlas_is_not_created_without_emoji() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    // ASCII and CJK (a fallback family, but no colour glyph): no colour atlas.
    draw(&gpu, &mut r, &frame_of(40, 3, PLAIN_TEXT), true);
    draw(&gpu, &mut r, &frame_of(10, 1, "漢字".as_bytes()), true);
    assert!(!r.has_color_atlas());
    draw(&gpu, &mut r, &frame_of(10, 1, "😀".as_bytes()), true);
    assert!(r.has_color_atlas());
}

#[test]
fn emoji_is_drawn_in_colour() {
    let mut frame = frame_of(4, 1, "😀".as_bytes());
    frame.cursor = None;
    assert!(frame.cells[0].flags.contains(CellFlags::WIDE));
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let img = draw(&gpu, &mut r, &frame, true);
    check_golden("emoji", &img);
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (cx, cy) = (
        (MARGIN + m.width_px) as u32,
        (MARGIN + m.height_px / 2.0) as u32,
    );
    // Somewhere around the centre of the two cells the face is yellow, not grey.
    let saturation = (cx - 3..cx + 3)
        .flat_map(|x| (cy - 3..cy + 3).map(move |y| (x, y)))
        .map(|(x, y)| {
            let p = pixel(&img, x, y);
            p[..3].iter().max().unwrap() - p[..3].iter().min().unwrap()
        })
        .max()
        .unwrap();
    assert!(saturation > 60, "centre saturation {saturation}");
    // The right half of the emoji is drawn too.
    assert!(cell_max(&r, &img, 1, 0) > 100);
}
