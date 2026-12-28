//! Drawing off screen and comparing with the goldens.

use dolf_render::{
    Align, Canvas, Color, Gpu, GpuPreference, LogoId, Offscreen, RectF, TextStyle, TextSystem,
    UiRenderer,
};
use dolf_term::Rgb;

use super::golden::Image;

const BLACK: Rgb = Rgb { r: 0, g: 0, b: 0 };

pub(super) const TEXT: Color = Color(0x00ed_eded);

const ACCENT: Color = Color(0x004c_9ffe);

const SURFACE: Color = Color(0x001f_1f1f);

pub(super) const CLOSE_HOVER: Color = Color(0x00c4_2b1c);

/// Number of pixels inside `r` (DIPs, at `scale` pixels per DIP) brighter than the black
/// background: small features the golden budget could miss must still be drawn.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "test rectangles are small positive DIP values"
)]
pub(super) fn lit_pixels(img: &Image, r: RectF, scale: f32) -> usize {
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
pub(super) fn assert_small_features_drawn(img: &Image, scale: f32) {
    let glyph = lit_pixels(img, GLYPH_BOX, scale);
    let logo = lit_pixels(img, LOGO_BOX, scale);
    assert!(glyph >= 20, "E922 glyph box has {glyph} lit pixels");
    assert!(logo >= 20, "terminal logo box has {logo} lit pixels");
}

pub(super) fn ui(gpu: &Gpu) -> UiRenderer {
    UiRenderer::new(gpu, &TextSystem::new().unwrap()).unwrap()
}

/// Clears a `width` x `height` target to black, runs `f` on the canvas at `dpi` and reads it.
pub(super) fn render(width: u32, height: u32, dpi: u32, f: impl FnOnce(&mut dyn Canvas)) -> Image {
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
pub(super) fn primitives(c: &mut dyn Canvas) {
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
