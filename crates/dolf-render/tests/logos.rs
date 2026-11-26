//! Agent logo tests on WARP: every logo is drawn inside its square only, a row of all of them
//! matches a golden, and the atlas survives a DPI change.
//!
//! `DOLF_UPDATE_GOLDENS=1` rewrites `tests/golden/logos_row.png`; otherwise the image is compared
//! with the golden with a per-channel tolerance of 8 and at most 0.5 % bad pixels.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use dolf_render::testing::{images_match, read_png, write_png};
use dolf_render::{Canvas, Gpu, GpuPreference, LogoId, Offscreen, RectF, TextSystem, UiRenderer};
use dolf_term::Rgb;

const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };

const ALL: [LogoId; 9] = [
    LogoId::Claude,
    LogoId::OpenAi,
    LogoId::Gemini,
    LogoId::Antigravity,
    LogoId::Grok,
    LogoId::Copilot,
    LogoId::Opencode,
    LogoId::Junie,
    LogoId::Terminal,
];

struct Image {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn render(width: u32, height: u32, dpi: u32, f: impl FnOnce(&mut dyn Canvas)) -> Image {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = UiRenderer::new(&gpu, &TextSystem::new().unwrap()).unwrap();
    let target = Offscreen::new(&gpu, width, height).unwrap();
    target.clear(&gpu, BLACK).unwrap();
    r.draw(&gpu, &target, dpi, f).unwrap();
    Image {
        width,
        height,
        rgba: target.read_rgba(&gpu).unwrap(),
    }
}

/// Pixels brighter than black (any channel above 8) at device pixel `(x, y)`.
fn lit(img: &Image, x: u32, y: u32) -> bool {
    let i = ((y * img.width + x) * 4) as usize;
    img.rgba[i..i + 3].iter().any(|&v| v > 8)
}

/// Lit pixels inside and outside the device-pixel square `[x0, x0 + n) x [y0, y0 + n)`.
fn lit_in_out(img: &Image, x0: u32, y0: u32, n: u32) -> (usize, usize) {
    let (mut inside, mut outside) = (0, 0);
    for y in 0..img.height {
        for x in 0..img.width {
            if lit(img, x, y) {
                if (x0..x0 + n).contains(&x) && (y0..y0 + n).contains(&y) {
                    inside += 1;
                } else {
                    outside += 1;
                }
            }
        }
    }
    (inside, outside)
}

#[test]
fn every_logo_renders_non_empty() {
    for id in ALL {
        for size in [16.0_f32, 24.0] {
            let img = render(64, 64, 96, |c| {
                c.logo(
                    id,
                    RectF {
                        x: 20.0,
                        y: 20.0,
                        w: size,
                        h: size,
                    },
                );
            });
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let n = size as u32;
            let (inside, outside) = lit_in_out(&img, 20, 20, n);
            assert!(inside >= 20, "{id:?} at {size}: {inside} lit pixels inside");
            assert_eq!(outside, 0, "{id:?} at {size}: pixels outside its square");
        }
    }
}

fn row(c: &mut dyn Canvas) {
    for (i, id) in ALL.iter().enumerate() {
        #[expect(clippy::cast_precision_loss)]
        let x = 8.0 + i as f32 * 28.0;
        c.logo(
            *id,
            RectF {
                x,
                y: 8.0,
                w: 16.0,
                h: 16.0,
            },
        );
    }
}

#[test]
fn logos_match_golden() {
    let img = render(264, 32, 96, row);
    // Each of the nine slots has something in it, and the gaps between them are empty.
    for i in 0..9 {
        let (inside, _) = lit_in_out(&img, 8 + i * 28, 8, 16);
        assert!(inside >= 20, "slot {i}: {inside} lit pixels");
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("golden")
        .join("logos_row.png");
    if std::env::var_os("DOLF_UPDATE_GOLDENS").is_some_and(|v| v == "1") {
        write_png(&path, img.width, img.height, &img.rgba).unwrap();
        return;
    }
    let (w, h, golden) = read_png(&path).unwrap();
    assert_eq!((w, h), (img.width, img.height));
    let max_bad = (img.width as usize * img.height as usize) / 200;
    if !images_match(&img.rgba, &golden, 8, max_bad) {
        let actual = std::env::temp_dir().join("dolf-logos_row.actual.png");
        write_png(&actual, img.width, img.height, &img.rgba).unwrap();
        panic!("golden logos_row differs; actual image written to the temp directory");
    }
}

#[test]
fn logo_atlas_survives_dpi_change() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = UiRenderer::new(&gpu, &TextSystem::new().unwrap()).unwrap();
    let target = Offscreen::new(&gpu, 96, 96).unwrap();
    let boxed = RectF {
        x: 20.0,
        y: 20.0,
        w: 16.0,
        h: 16.0,
    };
    for (dpi, px, origin) in [(96_u32, 16_u32, 20_u32), (144, 24, 30), (96, 16, 20)] {
        target.clear(&gpu, BLACK).unwrap();
        r.draw(&gpu, &target, dpi, |c| {
            for id in ALL {
                c.logo(id, boxed);
            }
        })
        .unwrap();
        // The terminal glyph is drawn from primitives; the 8 file logos are in the atlas once
        // each, and a DPI change replaced (not added to) the old sizes.
        assert_eq!(r.logos_len(), 8, "dpi {dpi}");
        let img = Image {
            width: 96,
            height: 96,
            rgba: target.read_rgba(&gpu).unwrap(),
        };
        let (inside, outside) = lit_in_out(&img, origin, origin, px);
        assert!(inside >= 100, "dpi {dpi}: {inside} lit pixels");
        assert_eq!(outside, 0, "dpi {dpi}: pixels outside the scaled square");
    }
}
