//! Primitives, and the chrome over the grid.

use dolf_render::{
    FontSpec, Gpu, GpuPreference, GridRenderer, Offscreen, PaneDraw, RectF, RectPx, RenderError,
    TextSystem, UiRenderer,
};
use dolf_term::{GridSize, RenderFrame, Terminal, TerminalConfig};

use super::golden::check_golden;
use super::support::{CLOSE_HOVER, assert_small_features_drawn, primitives, render, ui};

const E_INVALIDARG_BITS: u32 = 0x8007_0057;

#[test]
fn ui_primitives_match_golden() {
    let img = render(320, 120, 96, primitives);
    assert_small_features_drawn(&img, 1.0);
    check_golden("ui_primitives", &img);
}

#[test]
fn ui_scales_with_dpi() {
    let img = render(480, 180, 144, |c| {
        assert!((c.scale() - 1.5).abs() < f32::EPSILON);
        primitives(c);
    });
    assert_small_features_drawn(&img, 1.5);
    check_golden("ui_primitives_144", &img);
}

fn frame_of(cols: u16, rows: u16, bytes: &[u8]) -> RenderFrame {
    let mut t = Terminal::new(GridSize::new(cols, rows), &TerminalConfig::default());
    t.advance(bytes);
    let mut f = RenderFrame::default();
    t.render_into(&mut f);
    f
}

#[test]
fn ui_draws_over_the_grid_without_clearing() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let text = TextSystem::new().unwrap();
    let mut grid = GridRenderer::new(&gpu, &text, FontSpec::terminal(96)).unwrap();
    let mut r = UiRenderer::new(&gpu, &text).unwrap();
    let (width, height) = (200, 60);
    let target = Offscreen::new(&gpu, width, height).unwrap();
    let frame = frame_of(20, 2, b"\x1b[42mPS C:\\> echo hola");
    grid.draw(&gpu, &target, &frame, (10.0, 10.0), true)
        .unwrap();
    let before = target.read_rgba(&gpu).unwrap();
    // The grid drew something besides the black background.
    assert!(
        before
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[..3] != [0, 0, 0])
    );

    let corner = RectF {
        x: 0.0,
        y: 0.0,
        w: 8.0,
        h: 8.0,
    };
    r.draw(&gpu, &target, 96, |c| c.fill_rect(corner, CLOSE_HOVER))
        .unwrap();
    let after = target.read_rgba(&gpu).unwrap();
    for y in 0..height {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            let px = &after[i..i + 4];
            if x < 8 && y < 8 {
                assert_eq!(px, [0xc4, 0x2b, 0x1c, 0xff], "corner pixel ({x}, {y})");
            } else {
                assert_eq!(px, &before[i..i + 4], "grid pixel ({x}, {y}) changed");
            }
        }
    }
}

#[test]
fn ui_after_clipped_panes_is_not_clipped() {
    // The grid's scissor rectangle of the last pane must not clip the UI drawn next.
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let text = TextSystem::new().unwrap();
    let mut grid = GridRenderer::new(&gpu, &text, FontSpec::terminal(96)).unwrap();
    let mut r = UiRenderer::new(&gpu, &text).unwrap();
    let (width, height) = (200, 60);
    let target = Offscreen::new(&gpu, width, height).unwrap();
    let frame = frame_of(20, 2, b"\x1b[42mPS C:\\> echo hola");
    let pane = PaneDraw {
        frame: &frame,
        origin_px: (110.0, 10.0),
        clip_px: RectPx {
            x: 100,
            y: 5,
            w: 40,
            h: 20,
        },
        focused: true,
    };
    grid.draw_panes(&gpu, &target, &[pane]).unwrap();
    #[expect(clippy::cast_precision_loss, reason = "small test sizes")]
    let all = RectF {
        x: 0.0,
        y: 0.0,
        w: width as f32,
        h: height as f32,
    };
    r.draw(&gpu, &target, 96, |c| c.fill_rect(all, CLOSE_HOVER))
        .unwrap();
    let after = target.read_rgba(&gpu).unwrap();
    assert!(
        after
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0xc4, 0x2b, 0x1c, 0xff])
    );
}

#[test]
fn ui_draw_rejects_bad_arguments_and_reports_device_loss() {
    let a = Gpu::new(GpuPreference::Warp).unwrap();
    let b = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = ui(&a);
    let on_a = Offscreen::new(&a, 8, 8).unwrap();
    let on_b = Offscreen::new(&b, 8, 8).unwrap();
    assert!(matches!(
        r.draw(&b, &on_b, 96, |_| {}),
        Err(RenderError::Hresult(E_INVALIDARG_BITS))
    ));
    assert!(matches!(
        r.draw(&a, &on_b, 96, |_| {}),
        Err(RenderError::Hresult(E_INVALIDARG_BITS))
    ));
    assert!(matches!(
        r.draw(&a, &on_a, 0, |_| {}),
        Err(RenderError::Hresult(E_INVALIDARG_BITS))
    ));
    r.draw(&a, &on_a, 96, |_| {}).unwrap();
    a.simulate_device_lost();
    assert!(matches!(
        r.draw(&a, &on_a, 96, |_| {}),
        Err(RenderError::DeviceLost)
    ));
}

#[test]
fn rect_helpers() {
    let r = RectF {
        x: 10.0,
        y: 20.0,
        w: 30.0,
        h: 40.0,
    };
    assert!(r.contains((10.0, 20.0)));
    assert!(r.contains((39.9, 59.9)));
    assert!(!r.contains((40.0, 30.0)));
    assert!(!r.contains((20.0, 60.0)));
    assert!(!r.contains((9.9, 30.0)));
    assert_eq!(
        r.inset(5.0),
        RectF {
            x: 15.0,
            y: 25.0,
            w: 20.0,
            h: 30.0
        }
    );
    // Insetting past the centre gives an empty rectangle, never a negative size.
    let empty = r.inset(100.0);
    assert!(empty.w == 0.0 && empty.h == 0.0, "{empty:?}");
}
