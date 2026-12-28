//! The canvas of a frame, over Direct2D.

use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_INTERPOLATION_MODE_LINEAR, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_ROUNDED_RECT,
    ID2D1DeviceContext, ID2D1SolidColorBrush,
};

use super::emoji::text_options;
use super::set_transform;
use crate::gpu::hresult_bits;
use crate::ui::fonts::{CachedLayout, UiFonts};
use crate::ui::logos::{CELL, LogoAtlas};
use crate::ui::text::{LayoutCache, UNBOUNDED};
use crate::ui::{Align, Canvas, Color, LogoId, RectF, TextStyle};

/// Widest layout, in DIPs: far wider than any window, so `measure` never trims.
const MAX_LAYOUT_WIDTH: f32 = 65_536.0;

/// Colour of `LogoId::Terminal`: the text colour of the chrome.
const TERMINAL_LOGO: Color = Color(0x00ed_eded);

fn color_f(c: Color) -> D2D1_COLOR_F {
    let (r, g, b) = c.rgb_f32();
    D2D1_COLOR_F { r, g, b, a: 1.0 }
}

fn finite(r: RectF) -> bool {
    r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite()
}

/// The canvas handed to the closure of `UiRenderer::draw`; only exists between `BeginDraw` and
/// `EndDraw` of its context.
pub(super) struct D2dCanvas<'a> {
    pub(super) ctx: &'a ID2D1DeviceContext,
    pub(super) brush: &'a ID2D1SolidColorBrush,
    pub(super) fonts: &'a UiFonts,
    pub(super) cache: &'a mut LayoutCache<CachedLayout>,
    pub(super) logos: &'a mut LogoAtlas,
    pub(super) scale: f32,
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

    fn text_stops(&mut self, s: &str, style: TextStyle) -> Vec<f32> {
        // Not cached: a field asks only when its text changes, and every edit is another text.
        self.fonts
            .stops(s, style, MAX_LAYOUT_WIDTH)
            .unwrap_or_else(|err| {
                tracing::warn!(
                    hresult = hresult_bits(err.code()),
                    len = s.len(),
                    "UI text stops failed"
                );
                vec![0.0; s.chars().count() + 1]
            })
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
