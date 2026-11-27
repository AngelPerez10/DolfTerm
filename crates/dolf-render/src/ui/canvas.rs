//! `UiRenderer`: one Direct2D device context drawing the UI canvas over a render target.

use std::fmt;

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_DEVICE_CONTEXT_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_DRAW_TEXT_OPTIONS_NONE,
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_ROUNDED_RECT,
    D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE, ID2D1Device, ID2D1DeviceContext, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;

use crate::RenderError;
use crate::gpu::{Gpu, hresult_bits, map_d2d_error, map_err};
use crate::target::{RenderTarget, ensure_same_device, invalid_arg};
use crate::text::TextSystem;
use crate::ui::fonts::{CachedLayout, UiFonts};
use crate::ui::logos::{CELL, LogoAtlas};
use crate::ui::text::{CACHE_CAPACITY, LayoutCache, UNBOUNDED};
use crate::ui::{Align, Canvas, Color, LogoId, RectF, TextStyle};

/// Highest DPI `UiRenderer::draw` accepts (1000 % scaling); Windows tops out at 500 %.
const MAX_DPI: u32 = 960;

/// Widest layout, in DIPs: far wider than any window, so `measure` never trims.
const MAX_LAYOUT_WIDTH: f32 = 65_536.0;

/// Colour of `LogoId::Terminal`: the text colour of the chrome.
const TERMINAL_LOGO: Color = Color(0x00ed_eded);

/// Draws the UI canvas with Direct2D over a render target, on top of what the grid renderer
/// drew there (it never clears).
///
/// Keeps one device context, one solid colour brush (recoloured for every call) and a bounded
/// cache of text layouts. The Direct2D bitmap over the target is cached by the target itself and
/// released before `Surface::resize`, so resizing needs no cooperation from the caller.
pub struct UiRenderer {
    /// The D3D device of the `Gpu` the renderer was created for.
    device: ID3D11Device,
    _d2d: ID2D1Device,
    ctx: ID2D1DeviceContext,
    brush: ID2D1SolidColorBrush,
    dpi: u32,
    /// Agent logos rasterised on the CPU; emptied when the DPI changes.
    logos: LogoAtlas,
    /// Declared before `fonts`: cached layouts are released before the fonts they use.
    cache: LayoutCache<CachedLayout>,
    fonts: UiFonts,
}

impl fmt::Debug for UiRenderer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiRenderer")
            .field("dpi", &self.dpi)
            .field("cache", &self.cache)
            .field("fonts", &self.fonts)
            .finish_non_exhaustive()
    }
}

impl UiRenderer {
    /// Creates the renderer for `gpu`: a device context (grayscale text antialiasing) on the
    /// Direct2D device of `gpu`, shared with the glyph atlases, and the UI fonts (Inter, Segoe
    /// Fluent Icons).
    ///
    /// # Errors
    /// `RenderError::DeviceLost` if the device is gone; `RenderError::Hresult` if a Direct2D or
    /// DirectWrite call fails.
    pub fn new(gpu: &Gpu, text: &TextSystem) -> Result<UiRenderer, RenderError> {
        gpu.check_device()?;
        let d2d = gpu.d2d()?;
        let white = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        // SAFETY: plain creation calls on the live Direct2D device and its new context; the
        // colour outlives the call.
        let (ctx, brush) = unsafe {
            let ctx = d2d
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)
                .map_err(map_err)?;
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = ctx
                .CreateSolidColorBrush(&raw const white, None)
                .map_err(map_err)?;
            (ctx, brush)
        };
        Ok(UiRenderer {
            device: gpu.device().clone(),
            _d2d: d2d,
            ctx,
            brush,
            dpi: 96,
            logos: LogoAtlas::new(),
            cache: LayoutCache::new(CACHE_CAPACITY),
            fonts: UiFonts::new(text)?,
        })
    }

    /// Sets the DPI the canvas is drawn at (`draw` also sets it). A DPI of 0 or above 960 is
    /// ignored. Text layouts are in DIPs and stay cached across DPI changes.
    pub fn set_dpi(&mut self, dpi: u32) {
        if (1..=MAX_DPI).contains(&dpi) {
            if dpi != self.dpi {
                // Logos are rasterised per pixel size: the old sizes are not asked for again.
                self.logos.invalidate();
            }
            self.dpi = dpi;
        }
    }

    /// Runs `f` on a canvas over `target` at `dpi`, between one `BeginDraw` and `EndDraw`. The
    /// target is not cleared: the canvas draws on top of what is there (the grid).
    ///
    /// # Errors
    /// `RenderError::DeviceLost` if the device is gone or Direct2D asks for the target to be
    /// recreated (`D2DERR_RECREATE_TARGET`); `RenderError::Hresult(E_INVALIDARG)` if `gpu` is
    /// not the device of the renderer or of `target`, if `target` has no view (a `Surface` after
    /// a failed resize) or if `dpi` is 0 or above 960 (nothing is drawn);
    /// `RenderError::Hresult` if a Direct2D call fails.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        target: &dyn RenderTarget,
        dpi: u32,
        f: impl FnOnce(&mut dyn Canvas),
    ) -> Result<(), RenderError> {
        gpu.check_device()?;
        ensure_same_device(&self.device, gpu)?;
        if !(1..=MAX_DPI).contains(&dpi) {
            return Err(invalid_arg());
        }
        self.set_dpi(dpi);
        let bitmap = target.ui_bitmap(gpu, &self.ctx)?;
        #[expect(
            clippy::cast_precision_loss,
            reason = "DPI values are at most 960, far below 2^24"
        )]
        let dpi = self.dpi as f32;
        // SAFETY: the bitmap was created by a context of this renderer's Direct2D device (the
        // target checks that and the D3D device); selecting it and setting the DPI and the
        // identity transform are plain state calls outside a draw.
        unsafe {
            self.ctx.SetTarget(&bitmap);
            self.ctx.SetDpi(dpi, dpi);
            set_transform(&self.ctx, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            self.ctx.BeginDraw();
        }
        // Ends the draw and deselects the bitmap even if `f` panics, so the context never keeps
        // a reference to the back buffer.
        let scope = DrawScope { ctx: &self.ctx };
        let mut canvas = D2dCanvas {
            ctx: &self.ctx,
            brush: &self.brush,
            fonts: &self.fonts,
            cache: &mut self.cache,
            logos: &mut self.logos,
            scale: dpi / 96.0,
        };
        f(&mut canvas);
        scope.end().map_err(|err| map_d2d_error(&err, "UI drawing"))
    }

    /// Number of logos rasterised in the atlas (test hook).
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn logos_len(&self) -> usize {
        self.logos.len()
    }

    /// Number of cached text layouts (test hook).
    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }
}

/// Ends a Direct2D draw and deselects the target when finished or dropped.
struct DrawScope<'a> {
    ctx: &'a ID2D1DeviceContext,
}

impl DrawScope<'_> {
    fn end(self) -> windows::core::Result<()> {
        let ctx = self.ctx;
        std::mem::forget(self);
        finish(ctx)
    }
}

impl Drop for DrawScope<'_> {
    fn drop(&mut self) {
        // Only reached when the drawing closure panicked: the error is moot.
        let _ = finish(self.ctx);
    }
}

fn finish(ctx: &ID2D1DeviceContext) -> windows::core::Result<()> {
    // SAFETY: `ctx` is between `BeginDraw` and `EndDraw` (see `UiRenderer::draw`); deselecting
    // the target afterwards is a plain state call.
    unsafe {
        let ended = ctx.EndDraw(None, None);
        ctx.SetTarget(None);
        ended
    }
}

/// Sets the world transform `[m11, m12, m21, m22, dx, dy]` (in DIPs).
///
/// # Safety
/// Plain state call; `ctx` is a live device context.
#[expect(
    clippy::default_trait_access,
    reason = "`windows` does not re-export `windows_numerics::Matrix3x2`, so it cannot be named"
)]
unsafe fn set_transform(ctx: &ID2D1DeviceContext, m: [f32; 6]) {
    let mut t = Default::default();
    // SAFETY: the out-pointer refers to a live local; the transform is then fully overwritten.
    unsafe {
        ctx.GetTransform(&raw mut t);
        t.M11 = m[0];
        t.M12 = m[1];
        t.M21 = m[2];
        t.M22 = m[3];
        t.M31 = m[4];
        t.M32 = m[5];
        ctx.SetTransform(&raw const t);
    }
}

fn color_f(c: Color) -> D2D1_COLOR_F {
    let (r, g, b) = c.rgb_f32();
    D2D1_COLOR_F { r, g, b, a: 1.0 }
}

fn finite(r: RectF) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite()
}

/// How `s` is drawn: with colour fonts only when it holds an emoji-presentation character (any
/// character from U+1F000 up, or one of [`BMP_EMOJI_PRESENTATION`]) or the emoji variation
/// selector U+FE0F. Otherwise symbols such as U+2733 that also have a colour glyph in Segoe UI
/// Emoji (agent titles use them) are drawn in the text colour, like the rest of the string.
fn text_options(s: &str) -> D2D1_DRAW_TEXT_OPTIONS {
    if wants_colour(s) {
        D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT
    } else {
        D2D1_DRAW_TEXT_OPTIONS_NONE
    }
}

fn wants_colour(s: &str) -> bool {
    s.chars().any(|ch| {
        ch >= '\u{1F000}' || ch == '\u{FE0F}' || {
            let c = u32::from(ch);
            BMP_EMOJI_PRESENTATION
                .binary_search_by(|&(lo, hi)| {
                    if hi < c {
                        std::cmp::Ordering::Less
                    } else if lo > c {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Equal
                    }
                })
                .is_ok()
        }
    })
}

/// The characters below U+1F000 with `Emoji_Presentation=Yes` (Unicode `emoji-data.txt`), as
/// sorted inclusive ranges: they show as emoji without U+FE0F (U+2705, U+2B50, U+26A1, ...).
const BMP_EMOJI_PRESENTATION: [(u32, u32); 33] = [
    (0x231A, 0x231B),
    (0x23E9, 0x23EC),
    (0x23F0, 0x23F0),
    (0x23F3, 0x23F3),
    (0x25FD, 0x25FE),
    (0x2614, 0x2615),
    (0x2648, 0x2653),
    (0x267F, 0x267F),
    (0x2693, 0x2693),
    (0x26A1, 0x26A1),
    (0x26AA, 0x26AB),
    (0x26BD, 0x26BE),
    (0x26C4, 0x26C5),
    (0x26CE, 0x26CE),
    (0x26D4, 0x26D4),
    (0x26EA, 0x26EA),
    (0x26F2, 0x26F3),
    (0x26F5, 0x26F5),
    (0x26FA, 0x26FA),
    (0x26FD, 0x26FD),
    (0x2705, 0x2705),
    (0x270A, 0x270B),
    (0x2728, 0x2728),
    (0x274C, 0x274C),
    (0x274E, 0x274E),
    (0x2753, 0x2755),
    (0x2757, 0x2757),
    (0x2795, 0x2797),
    (0x27B0, 0x27B0),
    (0x27BF, 0x27BF),
    (0x2B1B, 0x2B1C),
    (0x2B50, 0x2B50),
    (0x2B55, 0x2B55),
];

/// The canvas handed to the closure of `UiRenderer::draw`; only exists between `BeginDraw` and
/// `EndDraw` of its context.
struct D2dCanvas<'a> {
    ctx: &'a ID2D1DeviceContext,
    brush: &'a ID2D1SolidColorBrush,
    fonts: &'a UiFonts,
    cache: &'a mut LayoutCache<CachedLayout>,
    logos: &'a mut LogoAtlas,
    scale: f32,
}

impl D2dCanvas<'_> {
    /// `v` DIPs rounded to the nearest device pixel.
    fn snap(&self, v: f32) -> f32 {
        (v * self.scale).round() / self.scale
    }

    /// `width` DIPs rounded to whole device pixels, at least one.
    fn device_width(&self, width: f32) -> f32 {
        (width * self.scale).round().max(1.0) / self.scale
    }

    /// `r` with its edges snapped to device pixels.
    fn snapped(&self, r: RectF) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.snap(r.x),
            top: self.snap(r.y),
            right: self.snap(r.x + r.w),
            bottom: self.snap(r.y + r.h),
        }
    }

    fn set_color(&self, c: Color) {
        let color = color_f(c);
        // SAFETY: plain state call on the brush; the colour outlives the call.
        unsafe { self.brush.SetColor(&raw const color) };
    }

    fn round_rect(rect: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
        let max = ((rect.right - rect.left).min(rect.bottom - rect.top) / 2.0).max(0.0);
        let radius = radius.clamp(0.0, max);
        D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        }
    }

    /// The cached layout of `s` in `style`, at most `width` whole DIPs wide (`UNBOUNDED`: no
    /// limit). `None` (logged, without the text) if DirectWrite fails.
    fn layout(&mut self, s: &str, style: TextStyle, width: u32) -> Option<CachedLayout> {
        let fonts = self.fonts;
        #[expect(
            clippy::cast_precision_loss,
            reason = "bounded widths are at most `MAX_LAYOUT_WIDTH`, exact in f32"
        )]
        let max_width = if width == UNBOUNDED {
            MAX_LAYOUT_WIDTH
        } else {
            width as f32
        };
        match self
            .cache
            .get_or_try_insert(style, width, s, || fonts.layout(s, style, max_width))
        {
            Ok(layout) => Some(layout.clone()),
            Err(err) => {
                tracing::warn!(
                    hresult = hresult_bits(err.code()),
                    len = s.len(),
                    "UI text layout failed"
                );
                None
            }
        }
    }

    /// Draws an agent logo from the atlas: a square of the smaller side of `r`, in whole device
    /// pixels, centred in `r` and snapped to the pixel grid.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "the side is clamped to 1..=4096 device pixels first"
    )]
    fn file_logo(&mut self, id: LogoId, r: RectF) {
        let px = (r.w.min(r.h) * self.scale).round().clamp(0.0, 4096.0) as u32;
        if px == 0 {
            return;
        }
        // Rasterised at most one cell wide; a larger logo is scaled up when drawn.
        let cell_px = px.min(CELL);
        let Some(at) = self.logos.get(self.ctx, id, cell_px) else {
            return;
        };
        let Some(bitmap) = self.logos.bitmap() else {
            return;
        };
        let side = px as f32 / self.scale;
        let x = self.snap(r.x + (r.w - side) / 2.0);
        let y = self.snap(r.y + (r.h - side) / 2.0);
        let dst = D2D_RECT_F {
            left: x,
            top: y,
            right: x + side,
            bottom: y + side,
        };
        // The atlas bitmap is at 96 DPI, so its source rectangle is in pixels.
        let src = D2D_RECT_F {
            left: at.x as f32,
            top: at.y as f32,
            right: (at.x + cell_px) as f32,
            bottom: (at.y + cell_px) as f32,
        };
        let mode = if cell_px == px {
            D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR
        } else {
            D2D1_INTERPOLATION_MODE_LINEAR
        };
        // SAFETY: the canvas only exists while its context is drawing; the bitmap was created by
        // that context and the rectangles outlive the call.
        unsafe {
            self.ctx.DrawBitmap(
                bitmap,
                Some(&raw const dst),
                1.0,
                mode,
                Some(&raw const src),
                None,
            );
        }
    }

    /// Fills the rectangle `[0, len] x [-width / 2, width / 2]` rotated to the direction
    /// `(cos, sin)` and moved to `from`: a line with flat ends.
    fn rotated_bar(&self, from: (f32, f32), (cos, sin): (f32, f32), len: f32, width: f32) {
        let half = width / 2.0;
        let bar = D2D_RECT_F {
            left: 0.0,
            top: -half,
            right: len,
            bottom: half,
        };
        // SAFETY: the canvas only exists while its context is drawing; the brush belongs to it
        // and the rectangle outlives the call. The transform is reset right after.
        unsafe {
            set_transform(self.ctx, [cos, sin, -sin, cos, from.0, from.1]);
            self.ctx.FillRectangle(&raw const bar, self.brush);
            set_transform(self.ctx, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        }
    }
}

impl Canvas for D2dCanvas<'_> {
    fn fill_rect(&mut self, r: RectF, c: Color) {
        if !finite(r) {
            return;
        }
        let rect = self.snapped(r);
        self.set_color(c);
        // SAFETY: the canvas only exists while its context is drawing; the brush belongs to it
        // and the rectangle outlives the call.
        unsafe { self.ctx.FillRectangle(&raw const rect, self.brush) };
    }

    fn fill_round_rect(&mut self, r: RectF, radius: f32, c: Color) {
        if !finite(r) || !radius.is_finite() {
            return;
        }
        let rr = Self::round_rect(self.snapped(r), radius);
        self.set_color(c);
        // SAFETY: as `fill_rect`.
        unsafe { self.ctx.FillRoundedRectangle(&raw const rr, self.brush) };
    }

    fn stroke_round_rect(&mut self, r: RectF, radius: f32, width: f32, c: Color) {
        if !finite(r) || !radius.is_finite() || !width.is_finite() {
            return;
        }
        let w = self.device_width(width);
        let mut rect = self.snapped(r);
        // The stroke is centred on the path: move the path in by half the stroke so the
        // stroke covers whole device pixels inside `r`.
        rect.left += w / 2.0;
        rect.top += w / 2.0;
        rect.right -= w / 2.0;
        rect.bottom -= w / 2.0;
        let rr = Self::round_rect(rect, radius);
        self.set_color(c);
        // SAFETY: as `fill_rect`.
        unsafe {
            self.ctx
                .DrawRoundedRectangle(&raw const rr, self.brush, w, None);
        }
    }

    #[expect(
        clippy::float_cmp,
        reason = "only exactly horizontal or vertical lines are snapped to the pixel grid"
    )]
    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, c: Color) {
        let coords = [from.0, from.1, to.0, to.1, width];
        if coords.iter().any(|v| !v.is_finite()) {
            return;
        }
        if from.1 == to.1 || from.0 == to.0 {
            // Axis-aligned: whole device pixels across, the near edge snapped, so a line is never
            // smeared over two pixels.
            let w = self.device_width(width);
            let rect = if from.1 == to.1 {
                let top = self.snap(from.1 - w / 2.0);
                D2D_RECT_F {
                    left: self.snap(from.0.min(to.0)),
                    top,
                    right: self.snap(from.0.max(to.0)),
                    bottom: top + w,
                }
            } else {
                let left = self.snap(from.0 - w / 2.0);
                D2D_RECT_F {
                    left,
                    top: self.snap(from.1.min(to.1)),
                    right: left + w,
                    bottom: self.snap(from.1.max(to.1)),
                }
            };
            self.set_color(c);
            // SAFETY: as `fill_rect`.
            unsafe { self.ctx.FillRectangle(&raw const rect, self.brush) };
            return;
        }
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let len = dx.hypot(dy);
        self.set_color(c);
        self.rotated_bar(from, (dx / len, dy / len), len, width.max(1.0 / self.scale));
    }

    #[expect(
        clippy::default_trait_access,
        reason = "`windows` does not re-export `windows_numerics::Vector2`, so it cannot be named"
    )]
    fn text(&mut self, r: RectF, s: &str, style: TextStyle, c: Color, align: Align) -> f32 {
        if s.is_empty() || !finite(r) || r.w < 1.0 {
            return 0.0;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "clamped to 1..=MAX_LAYOUT_WIDTH first"
        )]
        // Rounded down, so the text never reaches past `r.w` (callers rely on that to keep
        // titles inside their tab).
        let width = r.w.floor().clamp(1.0, MAX_LAYOUT_WIDTH) as u32;
        let Some(layout) = self.layout(s, style, width) else {
            return 0.0;
        };
        #[expect(
            clippy::cast_precision_loss,
            reason = "at most `MAX_LAYOUT_WIDTH`, exact in f32"
        )]
        let drawn = layout.width.min(width as f32);
        let left = match align {
            Align::Start => r.x,
            Align::Center => r.x + (r.w - drawn) / 2.0,
            Align::End => r.x + r.w - drawn,
        };
        let top = r.y + (r.h - layout.height) / 2.0;
        let (left, top) = (self.snap(left), self.snap(top));
        self.set_color(c);
        // SAFETY: the canvas only exists while its context is drawing; the layout and the
        // brush are live. The origin is passed as a translation (the default origin is 0, 0)
        // and the transform is reset right after.
        unsafe {
            set_transform(self.ctx, [1.0, 0.0, 0.0, 1.0, left, top]);
            self.ctx.DrawTextLayout(
                Default::default(),
                &layout.layout,
                self.brush,
                text_options(s),
            );
            set_transform(self.ctx, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        }
        drawn
    }

    fn measure(&mut self, s: &str, style: TextStyle) -> f32 {
        if s.is_empty() {
            return 0.0;
        }
        // Rounded up: `text` rounds the rectangle width down, so a rectangle exactly as wide
        // as the measure must still hold the whole text.
        self.layout(s, style, UNBOUNDED)
            .map_or(0.0, |l| l.width.ceil())
    }

    fn logo(&mut self, id: LogoId, r: RectF) {
        if !finite(r) {
            return;
        }
        if id != LogoId::Terminal {
            self.file_logo(id, r);
            return;
        }
        // The prototype's terminal glyph, designed on a 14 x 14 grid: a 14 x 12 rounded
        // rectangle (radius 2) one unit from the top, and a ">" prompt stroked 1.3 wide.
        let (sx, sy) = (r.w / 14.0, r.h / 14.0);
        let unit = sx.min(sy);
        let at = |x: f32, y: f32| (r.x + x * sx, r.y + y * sy);
        self.stroke_round_rect(
            RectF {
                x: r.x,
                y: r.y + sy,
                w: r.w,
                h: 12.0 * sy,
            },
            2.0 * unit,
            unit,
            TERMINAL_LOGO,
        );
        let prompt = [at(4.0, 5.0), at(6.5, 7.0), at(4.0, 9.0)];
        for pair in prompt.windows(2) {
            self.line(pair[0], pair[1], 1.3 * unit, TERMINAL_LOGO);
        }
    }

    fn scale(&self) -> f32 {
        self.scale
    }
}

#[cfg(test)]
mod tests {
    use super::{BMP_EMOJI_PRESENTATION, wants_colour};

    #[test]
    fn colour_only_for_emoji_presentation() {
        // Text presentation: the agents' asterisk, braille spinner dots, plain text.
        for s in ["\u{2733} Claude", "\u{2802}", "abc", "\u{2734}", "\u{3030}"] {
            assert!(!wants_colour(s), "{s:?}");
        }
        // Emoji presentation in the BMP, at and between the edges of the ranges.
        for s in [
            "\u{2705}", "\u{2B50}", "\u{26A1}", "\u{231A}", "\u{231B}", "\u{2650}", "\u{2B55}",
        ] {
            assert!(wants_colour(s), "{s:?}");
        }
        assert!(wants_colour("\u{1F600}"));
        assert!(wants_colour("\u{2733}\u{FE0F}"));
    }

    #[test]
    fn emoji_presentation_ranges_are_sorted_and_disjoint() {
        for pair in BMP_EMOJI_PRESENTATION.windows(2) {
            assert!(pair[0].0 <= pair[0].1 && pair[0].1 < pair[1].0, "{pair:?}");
        }
    }
}
