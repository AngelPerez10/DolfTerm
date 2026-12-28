//! Frames, drawing off screen and reading the pixels.

use dolf_render::{
    FontSpec, Gpu, GpuPreference, GridRenderer, Offscreen, PaneDraw, RectPx, TextSystem,
};
use dolf_term::{GridSize, RenderFrame, Rgb, Terminal, TerminalConfig};

use super::golden::{Image, check_golden, updating_goldens};

/// Inner margin of the terminal: 10 DIP, which is 10 px at 96 DPI.
pub(super) const MARGIN: f32 = 10.0;

pub(super) fn frame_of(cols: u16, rows: u16, bytes: &[u8]) -> RenderFrame {
    let mut t = Terminal::new(GridSize::new(cols, rows), &TerminalConfig::default());
    t.advance(bytes);
    let mut f = RenderFrame::default();
    t.render_into(&mut f);
    f
}

pub(super) fn renderer(gpu: &Gpu) -> GridRenderer {
    GridRenderer::new(gpu, &TextSystem::new().unwrap(), FontSpec::terminal(96)).unwrap()
}

/// Size of the target that holds `frame` plus the margin on every side.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "cell metrics are small whole positive pixel values"
)]
pub(super) fn target_size(r: &GridRenderer, frame: &RenderFrame) -> (u32, u32) {
    let m = r.metrics();
    let w = f32::from(frame.cols) * m.width_px + 2.0 * MARGIN;
    let h = f32::from(frame.rows) * m.height_px + 2.0 * MARGIN;
    (w as u32, h as u32)
}

pub(super) fn draw_at(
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

pub(super) fn draw(gpu: &Gpu, r: &mut GridRenderer, frame: &RenderFrame, focused: bool) -> Image {
    draw_at(gpu, r, frame, (MARGIN, MARGIN), focused)
}

pub(super) fn render(cols: u16, rows: u16, bytes: &[u8], focused: bool) -> Image {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    draw(&gpu, &mut r, &frame_of(cols, rows, bytes), focused)
}

/// Compares `img` with a golden owned (and written) by another test. Skipped while the goldens
/// are being regenerated, so concurrent tests never read a half-written file.
pub(super) fn compare_reused_golden(name: &str, img: &Image) {
    if !updating_goldens() {
        check_golden(name, img);
    }
}

/// The RGBA pixel at (x, y).
pub(super) fn pixel(img: &Image, x: u32, y: u32) -> [u8; 4] {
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
pub(super) fn cell_max(r: &GridRenderer, img: &Image, col: u32, row: u32) -> u8 {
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

/// A renderer for the terminal font at `dpi`.
pub(super) fn renderer_at(gpu: &Gpu, dpi: u32) -> GridRenderer {
    GridRenderer::new(gpu, &TextSystem::new().unwrap(), FontSpec::terminal(dpi)).unwrap()
}

/// `frame_of` without a cursor, so only the cells are drawn.
pub(super) fn frame_without_cursor(cols: u16, rows: u16, bytes: &[u8]) -> RenderFrame {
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
pub(super) fn cell_px(r: &GridRenderer) -> (u32, u32) {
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
pub(super) fn pixels_off(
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

/// Draws `panes` (frame, clip, focused) into a fresh `width` x `height` target; each frame is
/// placed at its clip's corner plus the margin.
pub(super) fn draw_panes_img(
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

pub(super) fn whole(width: u32, height: u32) -> RectPx {
    RectPx {
        x: 0,
        y: 0,
        w: i32::try_from(width).unwrap(),
        h: i32::try_from(height).unwrap(),
    }
}

pub(super) fn all_black(img: &Image) -> bool {
    img.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .all(|p| *p == [0, 0, 0, 255])
}
