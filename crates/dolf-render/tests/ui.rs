//! UI canvas (Direct2D) tests on WARP: primitives, DPI scaling, ellipsis trimming, drawing over
//! the grid and the bounded text layout cache.
//!
//! `DOLF_UPDATE_GOLDENS=1` rewrites `tests/golden/ui_*.png`; otherwise every image is compared
//! with its golden with a per-channel tolerance of 8 and at most 0.5 % bad pixels (as
//! `tests/grid.rs`).
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use dolf_render::testing::{images_match, read_png, write_png};
use dolf_render::{
    Align, Canvas, Color, FontSpec, Gpu, GpuPreference, GridRenderer, LogoId, Offscreen, PaneDraw,
    RectF, RectPx, RenderError, TextStyle, TextSystem, UiRenderer,
};
use dolf_term::{GridSize, RenderFrame, Rgb, Terminal, TerminalConfig};

const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };
const TEXT: Color = Color(0x00ed_eded);
const ACCENT: Color = Color(0x004c_9ffe);
const SURFACE: Color = Color(0x001f_1f1f);
const CLOSE_HOVER: Color = Color(0x00c4_2b1c);
const E_INVALIDARG_BITS: u32 = 0x8007_0057;

struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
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
    let path = golden_path(name);
    if updating_goldens() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_png(&path, img.width, img.height, &img.rgba).unwrap();
        return;
    }
    let (w, h, golden) = read_png(&path)
        .unwrap_or_else(|e| panic!("missing golden {name} ({e}); run with DOLF_UPDATE_GOLDENS=1"));
    assert_eq!(
        (w, h),
        (img.width, img.height),
        "golden {name}: size differs"
    );
    let max_bad = (img.width as usize * img.height as usize) / 200;
    if !images_match(&img.rgba, &golden, 8, max_bad) {
        let actual = std::env::temp_dir().join(format!("dolf-ui-{name}.actual.png"));
        write_png(&actual, img.width, img.height, &img.rgba).unwrap();
        panic!("golden {name} differs; actual image written to the temp directory");
    }
}

/// Number of pixels inside `r` (DIPs, at `scale` pixels per DIP) brighter than the black
/// background: small features the golden budget could miss must still be drawn.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test rectangles are small positive DIP values"
)]
fn lit_pixels(img: &Image, r: RectF, scale: f32) -> usize {
    let x0 = (r.x * scale).floor() as u32;
    let y0 = (r.y * scale).floor() as u32;
    let x1 = (((r.x + r.w) * scale).ceil() as u32).min(img.width);
    let y1 = (((r.y + r.h) * scale).ceil() as u32).min(img.height);
    let mut lit = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * img.width + x) * 4) as usize;
            if img.rgba[i..i + 3].iter().any(|&v| v > 64) {
                lit += 1;
            }
        }
    }
    lit
}

const GLYPH_BOX: RectF = RectF {
    x: 170.0,
    y: 50.0,
    w: 30.0,
    h: 30.0,
};

const LOGO_BOX: RectF = RectF {
    x: 220.0,
    y: 58.0,
    w: 14.0,
    h: 14.0,
};

/// The caption glyph and the terminal logo are really drawn (each well over a few pixels).
fn assert_small_features_drawn(img: &Image, scale: f32) {
    let glyph = lit_pixels(img, GLYPH_BOX, scale);
    let logo = lit_pixels(img, LOGO_BOX, scale);
    assert!(glyph >= 20, "E922 glyph box has {glyph} lit pixels");
    assert!(logo >= 20, "terminal logo box has {logo} lit pixels");
}

fn ui(gpu: &Gpu) -> UiRenderer {
    UiRenderer::new(gpu, &TextSystem::new().unwrap()).unwrap()
}

/// Clears a `width` x `height` target to black, runs `f` on the canvas at `dpi` and reads it.
fn render(width: u32, height: u32, dpi: u32, f: impl FnOnce(&mut dyn Canvas)) -> Image {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = ui(&gpu);
    let target = Offscreen::new(&gpu, width, height).unwrap();
    target.clear(&gpu, BLACK).unwrap();
    r.draw(&gpu, &target, dpi, f).unwrap();
    Image {
        width,
        height,
        rgba: target.read_rgba(&gpu).unwrap(),
    }
}

/// Every primitive once, in DIPs of a 320 x 120 canvas.
fn primitives(c: &mut dyn Canvas) {
    let row = |x: f32| RectF {
        x,
        y: 10.0,
        w: 60.0,
        h: 30.0,
    };
    c.fill_rect(row(10.0), ACCENT);
    c.fill_round_rect(row(80.0), 8.0, SURFACE);
    c.stroke_round_rect(row(150.0), 6.0, 1.0, TEXT);
    c.line((220.0, 25.0), (310.0, 25.0), 1.0, CLOSE_HOVER);
    c.line((265.0, 12.0), (265.0, 38.0), 1.0, CLOSE_HOVER);
    let drawn = c.text(
        RectF {
            x: 10.0,
            y: 50.0,
            w: 150.0,
            h: 30.0,
        },
        "DolfTerm",
        TextStyle::Body,
        TEXT,
        Align::Start,
    );
    assert!(drawn > 0.0 && drawn < 150.0, "{drawn}");
    // ChromeMaximize in Segoe Fluent Icons.
    c.text(GLYPH_BOX, "\u{E922}", TextStyle::Glyph, TEXT, Align::Center);
    c.logo(LogoId::Terminal, LOGO_BOX);
    c.text(
        RectF {
            x: 10.0,
            y: 85.0,
            w: 300.0,
            h: 25.0,
        },
        "0123456789",
        TextStyle::Small,
        TEXT,
        Align::End,
    );
}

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

#[test]
fn long_text_is_trimmed_with_ellipsis() {
    let mut drawn = 0.0;
    let img = render(120, 40, 96, |c| {
        let full = c.measure("a very long tab title here", TextStyle::Body);
        assert!(full > 60.0, "{full}");
        assert!(c.measure("\u{2026}", TextStyle::Body) > 0.0);
        drawn = c.text(
            RectF {
                x: 10.0,
                y: 5.0,
                w: 60.0,
                h: 30.0,
            },
            "a very long tab title here",
            TextStyle::Body,
            TEXT,
            Align::Start,
        );
    });
    assert!(drawn > 8.0 && drawn <= 60.0, "{drawn}");
    // The ellipsis at the end of the cut text is drawn.
    let tail = RectF {
        x: 10.0 + drawn - 8.0,
        y: 5.0,
        w: 8.0,
        h: 30.0,
    };
    let lit = lit_pixels(&img, tail, 1.0);
    assert!(
        lit >= 2,
        "last 8 DIPs of the trimmed text have {lit} lit pixels"
    );
    check_golden("ui_trim", &img);
}

#[test]
fn text_never_exceeds_a_fractional_width() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = ui(&gpu);
    let target = Offscreen::new(&gpu, 200, 40).unwrap();
    r.draw(&gpu, &target, 96, |c| {
        let at = |w: f32| RectF {
            x: 0.0,
            y: 0.0,
            w,
            h: 30.0,
        };
        let title = "a very long tab title here";
        let drawn = c.text(at(60.6), title, TextStyle::Body, TEXT, Align::Start);
        assert!(drawn > 0.0 && drawn <= 60.6, "{drawn}");
        // Widths just under the natural width of a string: rounding the width up would let
        // the untrimmed text through, wider than the rectangle.
        for s in [
            "Tab",
            "Tab 1",
            "pwsh",
            "Session 42",
            "~/dev/DolfTerm",
            "Agent usage",
        ] {
            let full = c.measure(s, TextStyle::Body);
            for d in [0.05, 0.15, 0.25, 0.35, 0.45] {
                let w = full - d;
                let drawn = c.text(at(w), s, TextStyle::Body, TEXT, Align::Start);
                assert!(drawn <= w, "width {w}: drew {drawn}");
            }
        }
    })
    .unwrap();
}

/// A rectangle exactly as wide as `measure` draws the text whole: the same pixels as an
/// unbounded rectangle, no "…".
#[test]
fn text_fits_a_rectangle_of_its_measured_width() {
    let cases = [
        ("No agent", TextStyle::Body),
        ("C:/a", TextStyle::Body),
        ("Open terminal", TextStyle::BodySemi),
        ("TOKENS BY DAY", TextStyle::Label),
        ("6 models", TextStyle::Small),
        ("Agent usage", TextStyle::Title),
        ("61.3M", TextStyle::Kpi),
    ];
    for (s, style) in cases {
        let mut fitted = 0.0;
        let tight = render(300, 60, 96, |c| {
            let w = c.measure(s, style);
            assert!((w - w.round()).abs() < f32::EPSILON, "{s}: {w} not whole");
            let r = RectF {
                x: 10.0,
                y: 5.0,
                w,
                h: 50.0,
            };
            fitted = c.text(r, s, style, TEXT, Align::Start);
        });
        let wide = render(300, 60, 96, |c| {
            let r = RectF {
                x: 10.0,
                y: 5.0,
                w: 280.0,
                h: 50.0,
            };
            c.text(r, s, style, TEXT, Align::Start);
        });
        assert!(fitted > 0.0, "{s}");
        assert!(tight.rgba == wide.rgba, "{s} ({style:?}) was trimmed");
    }
}

#[test]
fn heavier_weights_are_wider() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = ui(&gpu);
    let target = Offscreen::new(&gpu, 8, 8).unwrap();
    r.draw(&gpu, &target, 96, |c| {
        let s = "Session 42";
        let body = c.measure(s, TextStyle::Body);
        let semi = c.measure(s, TextStyle::BodySemi);
        assert!(semi > body, "BodySemi {semi} vs Body {body}");
    })
    .unwrap();
}

#[test]
fn kpi_style_matches_golden() {
    let img = render(240, 60, 96, |c| {
        let kpi = c.measure("61.3M", TextStyle::Kpi);
        let title = c.measure("61.3M", TextStyle::Title);
        assert!(kpi > 2.0 * title, "Kpi {kpi} vs Title {title}");
        let drawn = c.text(
            RectF {
                x: 10.0,
                y: 5.0,
                w: 220.0,
                h: 50.0,
            },
            "61.3M 106 h",
            TextStyle::Kpi,
            TEXT,
            Align::Start,
        );
        assert!(drawn > 100.0 && drawn <= 220.0, "{drawn}");
    });
    check_golden("ui_kpi", &img);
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
fn text_cache_is_bounded() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = ui(&gpu);
    let target = Offscreen::new(&gpu, 16, 16).unwrap();
    r.draw(&gpu, &target, 96, |c| {
        for i in 0..2000 {
            assert!(c.measure(&format!("tab {i}"), TextStyle::Body) > 0.0);
        }
    })
    .unwrap();
    let len = r.cache_len();
    assert!(len > 0 && len <= 512, "{len}");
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

/// Draws `s` in white `Body` text on black, 200 x 40 DIP at 96 DPI.
fn white_text(s: &str) -> Image {
    render(200, 40, 96, |c| {
        c.text(
            RectF {
                x: 4.0,
                y: 0.0,
                w: 192.0,
                h: 40.0,
            },
            s,
            TextStyle::Body,
            Color(0x00ff_ffff),
            Align::Start,
        );
    })
}

/// Pixels whose green channel exceeds red by more than 40, and pixels whose channels differ by
/// more than 40 (any colour at all).
fn green_and_coloured(img: &Image) -> (usize, usize) {
    let mut green = 0;
    let mut coloured = 0;
    for px in img.rgba.as_chunks::<4>().0 {
        let (r, g, b) = (i32::from(px[0]), i32::from(px[1]), i32::from(px[2]));
        if g > r + 40 {
            green += 1;
        }
        if (r - g).abs() > 40 || (g - b).abs() > 40 || (r - b).abs() > 40 {
            coloured += 1;
        }
    }
    (green, coloured)
}

#[test]
fn text_presentation_chars_use_the_text_colour() {
    // U+2733 (eight spoked asterisk) has a green colour glyph in Segoe UI Emoji; as text it
    // must take the brush colour.
    let img = white_text("\u{2733} Claude Code");
    let (green, _) = green_and_coloured(&img);
    assert_eq!(green, 0, "the asterisk was drawn as a colour emoji");
    assert!(
        lit_pixels(
            &img,
            RectF {
                x: 4.0,
                y: 0.0,
                w: 16.0,
                h: 40.0
            },
            1.0
        ) >= 10
    );
}

#[test]
fn emoji_presentation_still_draws_in_colour() {
    let (_, coloured) = green_and_coloured(&white_text("\u{1F600}"));
    assert!(coloured >= 20, "only {coloured} coloured pixels");
    let (_, coloured) = green_and_coloured(&white_text("\u{2733}\u{FE0F}"));
    assert!(
        coloured >= 20,
        "U+FE0F asks for colour; {coloured} coloured pixels"
    );
}

#[test]
fn bmp_emoji_presentation_chars_draw_in_colour() {
    // Emoji_Presentation=Yes below U+1F000: check mark button, star, high voltage.
    for s in ["\u{2705}", "\u{2B50}", "\u{26A1}"] {
        let (_, coloured) = green_and_coloured(&white_text(s));
        assert!(coloured >= 20, "{s:?}: only {coloured} coloured pixels");
    }
}
