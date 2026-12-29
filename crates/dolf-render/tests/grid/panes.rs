//! Several panes in one frame.

use dolf_render::{
    FontSpec, Gpu, GpuPreference, GridRenderer, Offscreen, PaneDraw, RectPx, RenderError,
    TextSystem,
};
use dolf_term::Rgb;

use super::golden::{Image, check_golden};
use super::support::{
    MARGIN, all_black, cell_px, compare_reused_golden, draw_panes_img, frame_of,
    frame_without_cursor, pixel, renderer, target_size, whole,
};
use super::text::PLAIN_TEXT;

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
    assert_eq!([lr, lg, lb], [0x4c, 0x9f, 0xfe], "left pane background");
    let [rr, rg, rb, _] = pixel(&img, pw + 1 + x, y);
    assert_eq!([rr, rg, rb], [0xef, 0xc8, 0x66], "right pane background");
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

#[test]
fn black_spaces_in_an_overlapping_pane_cover_previous_text() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let first = frame_without_cursor(12, 2, b"\x1b[41mhello\r\nworld");
    let blank = frame_without_cursor(12, 2, b"");
    let size = target_size(&r, &first);
    let clip = whole(size.0, size.1);
    let bottom = (&first, clip, false);
    assert!(!all_black(&draw_panes_img(&gpu, &mut r, size, &[bottom])));
    let covered = draw_panes_img(&gpu, &mut r, size, &[bottom, (&blank, clip, true)]);
    assert!(all_black(&covered));
}
