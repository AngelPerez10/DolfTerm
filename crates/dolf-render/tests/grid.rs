//! Grid renderer golden-image tests (WARP, `FontSpec::terminal(96)`).
//!
//! `DOLF_UPDATE_GOLDENS=1` rewrites `tests/golden/*.png`; otherwise every image is compared with
//! its golden with a per-channel tolerance of 8 and at most 0.5 % bad pixels.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use dolf_render::testing::{images_match, read_png, write_png};
use dolf_render::{
    FontSpec, Gpu, GpuPreference, GridRenderer, Offscreen, PaneDraw, RectPx, RenderError,
    TextSystem,
};
use dolf_term::{CellFlags, GridSize, RenderFrame, Rgb, Terminal, TerminalConfig};

/// Inner margin of the terminal: 10 DIP, which is 10 px at 96 DPI.
const MARGIN: f32 = 10.0;

const PLAIN_TEXT: &[u8] = b"PS C:\\> echo hola";

struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn frame_of(cols: u16, rows: u16, bytes: &[u8]) -> RenderFrame {
    let mut t = Terminal::new(GridSize::new(cols, rows), &TerminalConfig::default());
    t.advance(bytes);
    let mut f = RenderFrame::default();
    t.render_into(&mut f);
    f
}

fn renderer(gpu: &Gpu) -> GridRenderer {
    GridRenderer::new(gpu, &TextSystem::new().unwrap(), FontSpec::terminal(96)).unwrap()
}

/// Size of the target that holds `frame` plus the margin on every side.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "cell metrics are small whole positive pixel values"
)]
fn target_size(r: &GridRenderer, frame: &RenderFrame) -> (u32, u32) {
    let m = r.metrics();
    let w = f32::from(frame.cols) * m.width_px + 2.0 * MARGIN;
    let h = f32::from(frame.rows) * m.height_px + 2.0 * MARGIN;
    (w as u32, h as u32)
}

fn draw_at(
    gpu: &Gpu,
    r: &mut GridRenderer,
    frame: &RenderFrame,
    origin: (f32, f32),
    focused: bool,
) -> Image {
    let (width, height) = target_size(r, frame);
    let target = Offscreen::new(gpu, width, height).unwrap();
    r.draw(gpu, &target, frame, origin, focused).unwrap();
    Image {
        width,
        height,
        rgba: target.read_rgba(gpu).unwrap(),
    }
}

fn draw(gpu: &Gpu, r: &mut GridRenderer, frame: &RenderFrame, focused: bool) -> Image {
    draw_at(gpu, r, frame, (MARGIN, MARGIN), focused)
}

fn render(cols: u16, rows: u16, bytes: &[u8], focused: bool) -> Image {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    draw(&gpu, &mut r, &frame_of(cols, rows, bytes), focused)
}

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join(format!("{name}.png"))
}

fn updating_goldens() -> bool {
    std::env::var_os("DOLF_UPDATE_GOLDENS").is_some_and(|v| v == "1")
}

/// Writes the golden (`DOLF_UPDATE_GOLDENS=1`) or compares `img` with it.
fn check_golden(name: &str, img: &Image) {
    if updating_goldens() {
        let path = golden_path(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_png(&path, img.width, img.height, &img.rgba).unwrap();
        return;
    }
    compare_golden(name, img);
}

/// Compares `img` with a golden owned (and written) by another test. Skipped while the goldens
/// are being regenerated, so concurrent tests never read a half-written file.
fn compare_reused_golden(name: &str, img: &Image) {
    if !updating_goldens() {
        compare_golden(name, img);
    }
}

fn compare_golden(name: &str, img: &Image) {
    let path = golden_path(name);
    let (w, h, golden) = read_png(&path)
        .unwrap_or_else(|e| panic!("missing golden {name} ({e}); run with DOLF_UPDATE_GOLDENS=1"));
    assert_eq!(
        (w, h),
        (img.width, img.height),
        "golden {name}: size differs"
    );
    let max_bad = (img.width as usize * img.height as usize) / 200;
    if !images_match(&img.rgba, &golden, 8, max_bad) {
        let actual = std::env::temp_dir().join(format!("dolf-grid-{name}.actual.png"));
        write_png(&actual, img.width, img.height, &img.rgba).unwrap();
        panic!("golden {name} differs; actual image written to the temp directory");
    }
}

/// The RGBA pixel at (x, y).
fn pixel(img: &Image, x: u32, y: u32) -> [u8; 4] {
    let i = ((y * img.width + x) * 4) as usize;
    [
        img.rgba[i],
        img.rgba[i + 1],
        img.rgba[i + 2],
        img.rgba[i + 3],
    ]
}

/// Brightest channel value inside the cell (col, row) drawn at the default margin.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "cell metrics are small whole positive pixel values"
)]
fn cell_max(r: &GridRenderer, img: &Image, col: u32, row: u32) -> u8 {
    let m = r.metrics();
    let (cw, ch) = (m.width_px as u32, m.height_px as u32);
    let (x0, y0) = (MARGIN as u32 + col * cw, MARGIN as u32 + row * ch);
    let mut max = 0;
    for y in y0..y0 + ch {
        for x in x0..x0 + cw {
            max = max.max(pixel(img, x, y)[..3].iter().copied().max().unwrap_or(0));
        }
    }
    max
}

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
fn golden_cursor_focused_and_unfocused() {
    // The cursor sits on the 'h' of "hola", so the focused block shows the glyph in black.
    let bytes = b"PS C:\\> echo hola\x1b[4D";
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let frame = frame_of(40, 3, bytes);
    let focused = draw(&gpu, &mut r, &frame, true);
    let unfocused = draw(&gpu, &mut r, &frame, false);
    check_golden("cursor_focused", &focused);
    check_golden("cursor_unfocused", &unfocused);

    // Focused: the cursor cell is #ededed (its corner pixel is never glyph coverage).
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (x, y) = ((MARGIN + 13.0 * m.width_px) as u32, MARGIN as u32);
    assert_eq!(pixel(&focused, x, y), [0xed, 0xed, 0xed, 255]);
    // Unfocused: a 1 px outline, so the corner is #ededed and the centre is not.
    assert_eq!(pixel(&unfocused, x, y), [0xed, 0xed, 0xed, 255]);
    assert_ne!(pixel(&unfocused, x + 1, y + 1), [0xed, 0xed, 0xed, 255]);
}

#[test]
fn cursor_on_a_wide_spacer_covers_both_halves() {
    // "日" fills columns 0-1; CSI D puts the cursor on column 1, its WIDE_SPACER half, which
    // has no record of its own: the cursor must still cover the whole character.
    let frame = frame_of(10, 1, "日\x1b[D".as_bytes());
    assert_eq!(frame.cursor.map(|c| (c.row, c.col)), Some((0, 1)));
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let focused = draw(&gpu, &mut r, &frame, true);
    let unfocused = draw(&gpu, &mut r, &frame, false);
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (x0, y0, cw, ch) = (
        MARGIN as u32,
        MARGIN as u32,
        m.width_px as u32,
        m.height_px as u32,
    );
    let cursor = [0xed, 0xed, 0xed, 255];
    let black = [0, 0, 0, 255];
    // Focused block: both halves recoloured (top row corners carry no glyph coverage), and
    // nothing past them.
    for x in [x0, x0 + cw - 1, x0 + cw, x0 + 2 * cw - 1] {
        assert_eq!(pixel(&focused, x, y0), cursor, "focused, x = {x}");
        assert_eq!(pixel(&focused, x, y0 + ch - 1), cursor, "focused, x = {x}");
    }
    assert_eq!(pixel(&focused, x0 + 2 * cw, y0), black);
    // Unfocused: one 1 px outline around both cells, with its right edge at the end of the
    // second cell (not at the end of the first).
    assert_eq!(pixel(&unfocused, x0, y0 + ch / 2), cursor);
    assert_eq!(pixel(&unfocused, x0 + 2 * cw - 1, y0 + ch / 2), cursor);
    assert_eq!(pixel(&unfocused, x0 + cw, y0), cursor);
    assert_eq!(pixel(&unfocused, x0 + cw, y0 + ch - 1), cursor);
    assert_ne!(pixel(&unfocused, x0 + cw - 1, y0 + ch / 2), cursor);
    assert_eq!(pixel(&unfocused, x0 + 2 * cw, y0), black);
}

#[test]
fn golden_cursor_bar_shapes() {
    // DECSCUSR 4 (steady underline) and 6 (steady beam), cursor after the text.
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let underline = draw(&gpu, &mut r, &frame_of(40, 3, b"PS C:\\> \x1b[4 q"), true);
    let beam = draw(&gpu, &mut r, &frame_of(40, 3, b"PS C:\\> \x1b[6 q"), true);
    check_golden("cursor_underline", &underline);
    check_golden("cursor_beam", &beam);

    // The goldens' 0.5 % budget (115 px here) is larger than a cursor, so check its pixels:
    // the underline fills the bottom row of cell 8, the beam its left column.
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (x0, y0, cw, ch) = (
        (MARGIN + 8.0 * m.width_px) as u32,
        MARGIN as u32,
        m.width_px as u32,
        m.height_px as u32,
    );
    let cursor = [0xed, 0xed, 0xed, 255];
    let black = [0, 0, 0, 255];
    assert_eq!(pixel(&underline, x0 + cw / 2, y0 + ch - 1), cursor);
    assert_eq!(pixel(&underline, x0, y0 + ch / 2), black);
    assert_eq!(pixel(&beam, x0, y0 + ch / 2), cursor);
    assert_eq!(pixel(&beam, x0 + cw / 2, y0 + ch - 1), black);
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

/// Frame of 10x2 ("hello" / "漢字") with columns 1..=3 of row 0 and all of row 1 selected.
fn selection_frame() -> RenderFrame {
    let mut f = frame_of(10, 2, "hello\r\n漢字".as_bytes());
    for cell in &mut f.cells[1..=3] {
        cell.flags = cell.flags | CellFlags::SELECTED;
    }
    for cell in &mut f.cells[10..20] {
        cell.flags = cell.flags | CellFlags::SELECTED;
    }
    f.cursor = None;
    f
}

#[test]
fn selection_highlight() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let img = draw(&gpu, &mut r, &selection_frame(), true);
    check_golden("selection", &img);
}

#[test]
fn selected_cell_uses_selection_background() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let img = draw(&gpu, &mut r, &selection_frame(), true);
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (x0, y0, cw, ch) = (
        MARGIN as u32,
        MARGIN as u32,
        m.width_px as u32,
        m.height_px as u32,
    );
    let sel = [0x26, 0x4f, 0x78, 255];
    let black = [0, 0, 0, 255];
    // Top-left corners carry no glyph coverage.
    assert_eq!(pixel(&img, x0 + cw, y0), sel, "selected");
    assert_eq!(pixel(&img, x0 + 3 * cw, y0), sel, "last selected");
    assert_eq!(pixel(&img, x0, y0), black, "before the selection");
    assert_eq!(pixel(&img, x0 + 4 * cw, y0), black, "after the selection");
    // Both halves of the wide character on row 1.
    assert_eq!(pixel(&img, x0, y0 + ch), sel, "wide left half");
    assert_eq!(pixel(&img, x0 + cw, y0 + ch), sel, "wide right half");
    assert_eq!(pixel(&img, x0 + 3 * cw, y0 + ch), sel, "second wide char");
    // The text keeps its colour on the selection.
    assert!(
        cell_max(&r, &img, 1, 0) > 0x78,
        "glyph is drawn over the selection"
    );
}

#[test]
fn cursor_draws_over_the_selection() {
    let mut f = selection_frame();
    f.cursor = Some(dolf_term::RenderCursor {
        row: 0,
        col: 1,
        shape: dolf_term::CursorShape::Block,
    });
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let img = draw(&gpu, &mut r, &f, true);
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (x0, y0, cw) = (MARGIN as u32, MARGIN as u32, m.width_px as u32);
    assert_eq!(pixel(&img, x0 + cw, y0), [0xed, 0xed, 0xed, 255]);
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

// Box drawing and block elements (U+2500..U+259F) are drawn by hand, not by the font, so that
// neighbouring cells tile without seams.

/// Claude Code's block-art mascot, as it prints it (three rows).
const MASCOT: [&str; 3] = [" ▐▛███▜▌", "▝▜█████▛▘", "  ▘▘ ▝▝"];

/// A renderer for the terminal font at `dpi`.
fn renderer_at(gpu: &Gpu, dpi: u32) -> GridRenderer {
    GridRenderer::new(gpu, &TextSystem::new().unwrap(), FontSpec::terminal(dpi)).unwrap()
}

/// `frame_of` without a cursor, so only the cells are drawn.
fn frame_without_cursor(cols: u16, rows: u16, bytes: &[u8]) -> RenderFrame {
    let mut f = frame_of(cols, rows, bytes);
    f.cursor = None;
    f
}

/// Cell size of `r` in whole pixels.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "cell metrics are small whole positive pixel values"
)]
fn cell_px(r: &GridRenderer) -> (u32, u32) {
    let m = r.metrics();
    (m.width_px as u32, m.height_px as u32)
}

/// The pixels of the cells `cols` x `rows` (drawn at the default margin) that are not within 8
/// of `color` on every channel, as (x, y) relative to the top-left of that rectangle.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the margin is a small whole positive pixel value"
)]
fn pixels_off(
    r: &GridRenderer,
    img: &Image,
    cols: std::ops::Range<u32>,
    rows: std::ops::Range<u32>,
    color: [u8; 3],
) -> Vec<(u32, u32)> {
    let (cw, ch) = cell_px(r);
    let (x0, y0) = (
        MARGIN as u32 + cols.start * cw,
        MARGIN as u32 + rows.start * ch,
    );
    let (x1, y1) = (MARGIN as u32 + cols.end * cw, MARGIN as u32 + rows.end * ch);
    let mut off = Vec::new();
    for y in y0..y1 {
        for x in x0..x1 {
            let p = pixel(img, x, y);
            if (0..3).any(|k| p[k].abs_diff(color[k]) > 8) {
                off.push((x - x0, y - y0));
            }
        }
    }
    off
}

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

/// Draws `panes` (frame, clip, focused) into a fresh `width` x `height` target; each frame is
/// placed at its clip's corner plus the margin.
fn draw_panes_img(
    gpu: &Gpu,
    r: &mut GridRenderer,
    (width, height): (u32, u32),
    panes: &[(&RenderFrame, RectPx, bool)],
) -> Image {
    let target = Offscreen::new(gpu, width, height).unwrap();
    // Start from a non-black target: draw_panes must clear it.
    target.clear(gpu, Rgb { r: 200, g: 0, b: 0 }).unwrap();
    #[expect(
        clippy::cast_precision_loss,
        reason = "test rectangles are far below 2^24"
    )]
    let draws: Vec<PaneDraw<'_>> = panes
        .iter()
        .map(|&(frame, clip_px, focused)| PaneDraw {
            frame,
            origin_px: (clip_px.x as f32 + MARGIN, clip_px.y as f32 + MARGIN),
            clip_px,
            focused,
        })
        .collect();
    r.draw_panes(gpu, &target, &draws).unwrap();
    Image {
        width,
        height,
        rgba: target.read_rgba(gpu).unwrap(),
    }
}

fn whole(width: u32, height: u32) -> RectPx {
    RectPx {
        x: 0,
        y: 0,
        w: i32::try_from(width).unwrap(),
        h: i32::try_from(height).unwrap(),
    }
}

fn all_black(img: &Image) -> bool {
    img.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| *p == [0, 0, 0, 255])
}

#[test]
fn golden_two_panes() {
    // Two different frames side by side with a 1 px black gap between their clips; the left
    // pane is focused (block cursor), the right one is not (hollow cursor).
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let left = frame_of(
        20,
        3,
        b"\x1b[31mleft\x1b[0m pane\r\n\x1b[44m  blue  \x1b[0m",
    );
    let right = frame_of(
        20,
        3,
        b"\x1b[32mright\x1b[0m pane\r\n\x1b[43m yellow \x1b[0m",
    );
    let (pw, height) = target_size(&r, &left);
    let width = 2 * pw + 1;
    let left_clip = whole(pw, height);
    let right_clip = RectPx {
        x: left_clip.w + 1,
        ..left_clip
    };
    let img = draw_panes_img(
        &gpu,
        &mut r,
        (width, height),
        &[(&left, left_clip, true), (&right, right_clip, false)],
    );
    check_golden("two_panes", &img);
    // The gap column is background.
    for y in 0..height {
        assert_eq!(pixel(&img, pw, y), [0, 0, 0, 255], "gap pixel at y={y}");
    }
    // Each pane drew its own row-1 background: blue on the left, yellow on the right.
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (x, y) = ((MARGIN + 1.0) as u32, (MARGIN + 1.5 * m.height_px) as u32);
    let [lr, lg, lb, _] = pixel(&img, x, y);
    assert!(lb > 100 && lr < 50 && lg < 50, "left pane background");
    let [rr, rg, rb, _] = pixel(&img, pw + 1 + x, y);
    assert!(rr > 100 && rg > 100 && rb < 50, "right pane background");
}

#[test]
fn pane_content_is_clipped_to_its_rect() {
    // An 80-column frame full of coloured cells drawn into a 20-column clip inside an
    // 80-column target: nothing is drawn outside the clip.
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let line = format!("\x1b[44m{}", "X".repeat(80 * 4));
    let frame = frame_of(80, 4, line.as_bytes());
    let (width, height) = target_size(&r, &frame);
    let (cw, _) = cell_px(&r);
    let clip = RectPx {
        x: i32::try_from(10 * cw).unwrap(),
        y: 5,
        w: i32::try_from(20 * cw).unwrap(),
        h: i32::try_from(height).unwrap() - 12,
    };
    let img = draw_panes_img(&gpu, &mut r, (width, height), &[(&frame, clip, true)]);
    let mut inside_lit = 0usize;
    for y in 0..height {
        for x in 0..width {
            let p = pixel(&img, x, y);
            let point = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
            if clip.contains(point) {
                inside_lit += usize::from(p != [0, 0, 0, 255]);
            } else {
                assert_eq!(p, [0, 0, 0, 255], "pixel ({x}, {y}) outside the clip");
            }
        }
    }
    assert!(inside_lit > 0, "the clip shows the frame");
}

#[test]
fn pane_content_is_clipped_at_its_top_and_left_edges() {
    // The frame starts above and to the left of the clip (as a scrolled or oversized pane
    // would): nothing is drawn above or left of the clip, and its top-left corner is covered.
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let line = format!("\x1b[44m{}", "X".repeat(40 * 6));
    let frame = frame_of(40, 6, line.as_bytes());
    let (width, height) = target_size(&r, &frame);
    let (cw, ch) = cell_px(&r);
    let clip = RectPx {
        x: i32::try_from(8 * cw).unwrap(),
        y: i32::try_from(2 * ch).unwrap(),
        w: i32::try_from(10 * cw).unwrap(),
        h: i32::try_from(2 * ch).unwrap(),
    };
    let target = Offscreen::new(&gpu, width, height).unwrap();
    target.clear(&gpu, Rgb { r: 200, g: 0, b: 0 }).unwrap();
    #[expect(
        clippy::cast_precision_loss,
        reason = "test rectangles are far below 2^24"
    )]
    let origin_px = (
        clip.x as f32 - 3.5 * cw as f32,
        clip.y as f32 - 1.5 * ch as f32,
    );
    let draws = [PaneDraw {
        frame: &frame,
        origin_px,
        clip_px: clip,
        focused: true,
    }];
    r.draw_panes(&gpu, &target, &draws).unwrap();
    let img = Image {
        width,
        height,
        rgba: target.read_rgba(&gpu).unwrap(),
    };
    for y in 0..height {
        for x in 0..width {
            let point = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
            if !clip.contains(point) {
                assert_eq!(
                    pixel(&img, x, y),
                    [0, 0, 0, 255],
                    "pixel ({x}, {y}) outside"
                );
            }
        }
    }
    let corner = pixel(
        &img,
        u32::try_from(clip.x).unwrap(),
        u32::try_from(clip.y).unwrap(),
    );
    assert_ne!(corner, [0, 0, 0, 255], "the clip's corner shows the frame");
}

#[test]
fn panes_survive_evicting_each_others_glyphs() {
    // Four atlas cells: pane B's four glyphs evict all of pane A's within one draw_panes. Both
    // panes still draw exactly as with the default atlas, on the first draw and the next.
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut small = GridRenderer::with_atlas_capacity(
        &gpu,
        &TextSystem::new().unwrap(),
        FontSpec::terminal(96),
        4,
    )
    .unwrap();
    let mut default = renderer(&gpu);
    let a = frame_without_cursor(10, 1, b"abcd");
    let b = frame_without_cursor(10, 1, b"wxyz");
    let (pw, height) = target_size(&default, &a);
    let width = 2 * pw + 1;
    let a_clip = whole(pw, height);
    let b_clip = RectPx {
        x: i32::try_from(pw + 1).unwrap(),
        ..a_clip
    };
    let panes = [(&a, a_clip, false), (&b, b_clip, false)];
    let expected = draw_panes_img(&gpu, &mut default, (width, height), &panes);
    assert!(!all_black(&expected));
    for round in 0..2 {
        let img = draw_panes_img(&gpu, &mut small, (width, height), &panes);
        assert_eq!(img.rgba, expected.rgba, "draw {round} differs");
    }
}

#[test]
fn unfocused_pane_draws_a_hollow_cursor() {
    let bytes = b"PS C:\\> echo hola\x1b[4D";
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let frame = frame_of(40, 3, bytes);
    let (width, height) = target_size(&r, &frame);
    let img = draw_panes_img(
        &gpu,
        &mut r,
        (width, height),
        &[(&frame, whole(width, height), false)],
    );
    compare_reused_golden("cursor_unfocused", &img);
}

#[test]
fn single_pane_draw_matches_existing_goldens() {
    // `draw_panes` with one pane covering the target is exactly `draw`.
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let cursor: &[u8] = b"PS C:\\> echo hola\x1b[4D";
    for (name, bytes) in [("plain_text", PLAIN_TEXT), ("cursor_focused", cursor)] {
        let frame = frame_of(40, 3, bytes);
        let (width, height) = target_size(&r, &frame);
        let img = draw_panes_img(
            &gpu,
            &mut r,
            (width, height),
            &[(&frame, whole(width, height), true)],
        );
        compare_reused_golden(name, &img);
    }
}

#[test]
fn empty_or_offscreen_pane_clip_draws_nothing() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let frame = frame_of(20, 2, b"\x1b[44mXXXXXXXXXX");
    let (width, height) = target_size(&r, &frame);
    let empty = RectPx {
        x: 4,
        y: 4,
        w: 0,
        h: 10,
    };
    let outside = RectPx {
        x: -500,
        y: 0,
        w: 100,
        h: 100,
    };
    let img = draw_panes_img(
        &gpu,
        &mut r,
        (width, height),
        &[(&frame, empty, true), (&frame, outside, true)],
    );
    assert!(all_black(&img));
}

#[test]
fn draw_panes_with_no_panes_clears_the_target() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    assert!(all_black(&draw_panes_img(&gpu, &mut r, (32, 16), &[])));
}

#[test]
fn draw_panes_rejects_a_non_finite_origin() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let target = Offscreen::new(&gpu, 32, 16).unwrap();
    let frame = frame_of(4, 1, b"x");
    let pane = PaneDraw {
        frame: &frame,
        origin_px: (f32::NAN, 0.0),
        clip_px: whole(32, 16),
        focused: true,
    };
    let result = r.draw_panes(&gpu, &target, &[pane]);
    assert!(matches!(result, Err(RenderError::Hresult(_))), "{result:?}");
}
