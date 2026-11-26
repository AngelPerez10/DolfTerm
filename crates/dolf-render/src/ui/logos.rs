//! The logo atlas: agent logos rasterised on the CPU, on demand, into one small bitmap of the UI
//! device context.
//!
//! Direct2D's SVG renderer on the GPU device keeps about 13 MiB of private memory for the life
//! of the process. So SVG documents are never drawn there: a logo is drawn once per pixel size by
//! a software Direct2D render target over a WIC bitmap, and only the resulting pixels are copied
//! into the atlas. The software factory, target and document are dropped right after, so nothing
//! big stays resident.
//!
//! The atlas has `ROWS` rows of `COLUMNS` cells of `CELL` x `CELL` pixels. A logo wider than a
//! cell is rasterised at `CELL` and scaled when drawn. When every cell is taken, the least
//! recently used one is reused.

use std::collections::HashSet;
use std::fmt;
use std::mem::ManuallyDrop;

use windows::Win32::Foundation::{E_INVALIDARG, E_OUTOFMEMORY, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_U, D2D_SIZE_F, D2D_SIZE_U, D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F,
    D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_BITMAP_OPTIONS_NONE, D2D1_BITMAP_PROPERTIES1, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1CreateFactory,
    ID2D1Bitmap1, ID2D1DeviceContext, ID2D1DeviceContext5, ID2D1Factory,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapCacheOnLoad, WICBitmapDitherTypeNone, WICBitmapInterpolationModeHighQualityCubic,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize,
};
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::core::Interface;

use crate::ui::LogoId;

/// Side of an atlas cell, in pixels.
pub(crate) const CELL: u32 = 48;
/// Cells per atlas row.
const COLUMNS: u32 = 16;
/// Atlas rows.
const ROWS: u32 = 4;
const CAPACITY: usize = (COLUMNS * ROWS) as usize;

/// Colour monochrome logos take in place of `currentColor`: the text colour of the chrome.
const MONO_COLOR: &str = "#ededed";

// lobehub icons (MIT), see `assets/logos/NOTICE.txt`.
static CLAUDE: &str = include_str!("../../assets/logos/claude-color.svg");
static OPENAI: &str = include_str!("../../assets/logos/openai.svg");
static GEMINI: &str = include_str!("../../assets/logos/gemini-color.svg");
static GROK: &str = include_str!("../../assets/logos/grok.svg");
static COPILOT: &str = include_str!("../../assets/logos/githubcopilot.svg");
static OPENCODE: &str = include_str!("../../assets/logos/opencode.svg");
static JUNIE: &str = include_str!("../../assets/logos/junie-color.svg");
/// `antigravity-color.svg` rendered offline by resvg: Direct2D's SVG renderer lacks `<mask>`
/// and `feGaussianBlur`. Downscaled with WIC.
static ANTIGRAVITY_PNG: &[u8] = include_bytes!("../../assets/logos/antigravity-128.png");

/// The SVG source of `id`, or `None` for logos that are not SVG files (Antigravity is a PNG,
/// the terminal glyph is drawn from primitives).
fn svg_source(id: LogoId) -> Option<&'static str> {
    match id {
        LogoId::Claude => Some(CLAUDE),
        LogoId::OpenAi => Some(OPENAI),
        LogoId::Gemini => Some(GEMINI),
        LogoId::Grok => Some(GROK),
        LogoId::Copilot => Some(COPILOT),
        LogoId::Opencode => Some(OPENCODE),
        LogoId::Junie => Some(JUNIE),
        LogoId::Antigravity | LogoId::Terminal => None,
    }
}

type Key = (LogoId, u32);

struct Slot {
    key: Key,
    last_used: u64,
}

/// Top-left pixel of a cell in the atlas.
#[derive(Clone, Copy)]
pub(crate) struct Placed {
    pub(crate) x: u32,
    pub(crate) y: u32,
}

/// The atlas bitmap and the bookkeeping of its cells.
pub(crate) struct LogoAtlas {
    bitmap: Option<ID2D1Bitmap1>,
    slots: Vec<Option<Slot>>,
    /// Logos that failed to rasterise at a size: not retried until the atlas is invalidated.
    failed: HashSet<Key>,
    tick: u64,
}

impl fmt::Debug for LogoAtlas {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogoAtlas")
            .field("used", &self.len())
            .finish_non_exhaustive()
    }
}

impl LogoAtlas {
    pub(crate) fn new() -> LogoAtlas {
        LogoAtlas {
            bitmap: None,
            slots: (0..CAPACITY).map(|_| None).collect(),
            failed: HashSet::new(),
            tick: 0,
        }
    }

    /// Number of logos rasterised in the atlas.
    pub(crate) fn len(&self) -> usize {
        self.slots.iter().flatten().count()
    }

    /// Forgets every rasterised logo (the DPI changed, so the pixel sizes asked for change). The
    /// bitmap is kept and reused.
    pub(crate) fn invalidate(&mut self) {
        self.slots.iter_mut().for_each(|s| *s = None);
        self.failed.clear();
    }

    /// The atlas bitmap, once something has been rasterised.
    pub(crate) fn bitmap(&self) -> Option<&ID2D1Bitmap1> {
        self.bitmap.as_ref()
    }

    /// The cell of `id` at `px` pixels (at most `CELL`), rasterising it first if needed. `None`
    /// (logged, once per size, without anything but the size) if it cannot be rasterised.
    pub(crate) fn get(&mut self, ctx: &ID2D1DeviceContext, id: LogoId, px: u32) -> Option<Placed> {
        let key = (id, px.clamp(1, CELL));
        self.tick += 1;
        if let Some(i) = self
            .slots
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.key == key))
        {
            if let Some(slot) = self.slots[i].as_mut() {
                slot.last_used = self.tick;
            }
            return Some(cell_origin(i));
        }
        if self.failed.contains(&key) {
            return None;
        }
        match self.rasterise_into_atlas(ctx, key) {
            Ok(i) => Some(cell_origin(i)),
            Err(err) => {
                self.failed.insert(key);
                tracing::warn!(
                    hresult = crate::gpu::hresult_bits(err.code()),
                    px = key.1,
                    "logo rasterisation failed"
                );
                None
            }
        }
    }

    fn rasterise_into_atlas(
        &mut self,
        ctx: &ID2D1DeviceContext,
        key: Key,
    ) -> windows::core::Result<usize> {
        let pixels = rasterise(key.0, key.1)?;
        if self.bitmap.is_none() {
            self.bitmap = Some(create_atlas_bitmap(ctx)?);
        }
        let i = self.free_cell();
        let Placed { x, y } = cell_origin(i);
        let rect = D2D_RECT_U {
            left: x,
            top: y,
            right: x + key.1,
            bottom: y + key.1,
        };
        if let Some(bitmap) = &self.bitmap {
            // SAFETY: `rect` lies inside the bitmap (cell `i` is within the grid and `key.1` is
            // at most `CELL`), and `pixels` holds `key.1` rows of `key.1 * 4` bytes, the pitch
            // given.
            unsafe {
                bitmap.CopyFromMemory(Some(&raw const rect), pixels.as_ptr().cast(), key.1 * 4)?;
            }
        }
        self.slots[i] = Some(Slot {
            key,
            last_used: self.tick,
        });
        Ok(i)
    }

    /// An unused cell, or the least recently used one.
    fn free_cell(&self) -> usize {
        self.slots
            .iter()
            .position(Option::is_none)
            .or_else(|| {
                self.slots
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, s)| s.as_ref().map_or(0, |s| s.last_used))
                    .map(|(i, _)| i)
            })
            .unwrap_or(0)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the cell index is below CAPACITY (64)"
)]
fn cell_origin(i: usize) -> Placed {
    let i = i as u32;
    Placed {
        x: (i % COLUMNS) * CELL,
        y: (i / COLUMNS) * CELL,
    }
}

fn create_atlas_bitmap(ctx: &ID2D1DeviceContext) -> windows::core::Result<ID2D1Bitmap1> {
    let props = D2D1_BITMAP_PROPERTIES1 {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
        },
        // 96 DPI: one DIP of the bitmap is one pixel, so source rectangles are in pixels.
        dpiX: 96.0,
        dpiY: 96.0,
        bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
        colorContext: ManuallyDrop::new(None),
    };
    // SAFETY: plain creation call on the live context; no initial data, and `props` outlives it.
    unsafe {
        ctx.CreateBitmap(
            D2D_SIZE_U {
                width: COLUMNS * CELL,
                height: ROWS * CELL,
            },
            None,
            0,
            &raw const props,
        )
    }
}

/// Keeps COM initialised on this thread while the CPU rasteriser objects live.
struct ComScope {
    uninit: bool,
}

impl ComScope {
    fn enter() -> windows::core::Result<ComScope> {
        // SAFETY: no reserved pointer; balanced by `CoUninitialize` in `Drop` when it succeeds.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == RPC_E_CHANGED_MODE {
            // The thread is already in another apartment: COM is usable and not ours to undo.
            return Ok(ComScope { uninit: false });
        }
        hr.ok()?;
        Ok(ComScope { uninit: true })
    }
}

impl Drop for ComScope {
    fn drop(&mut self) {
        if self.uninit {
            // SAFETY: balances the successful `CoInitializeEx` of `enter` on this thread.
            unsafe { CoUninitialize() };
        }
    }
}

/// Rasterises `id` at `px` x `px` pixels into premultiplied BGRA, entirely on the CPU. Every
/// intermediate object is dropped before returning.
fn rasterise(id: LogoId, px: u32) -> windows::core::Result<Vec<u8>> {
    // Declared first, so it is dropped last: after every COM object below.
    let _com = ComScope::enter()?;
    // SAFETY: COM is initialised by `_com` on this thread; the CLSID is the WIC factory.
    let wic: IWICImagingFactory =
        unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let mut pixels = vec![0_u8; (px * px * 4) as usize];
    if id == LogoId::Antigravity {
        antigravity(&wic, px, &mut pixels)?;
    } else if let Some(src) = svg_source(id) {
        svg(&wic, src, px, &mut pixels)?;
    } else {
        return Err(windows::core::Error::from(E_INVALIDARG));
    }
    Ok(pixels)
}

/// Decodes the pre-rendered PNG and downscales it to `px` with high-quality cubic filtering.
fn antigravity(wic: &IWICImagingFactory, px: u32, out: &mut [u8]) -> windows::core::Result<()> {
    // SAFETY: WIC calls on live objects; the PNG is a `'static` slice that outlives the stream,
    // and `out` is `px * px * 4` bytes, the size of the scaled bitmap at the stride given.
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(ANTIGRAVITY_PNG)?;
        let decoder =
            wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        let frame = decoder.GetFrame(0)?;
        // Premultiply before scaling so edges do not fringe.
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(
            &frame,
            &GUID_WICPixelFormat32bppPBGRA,
            WICBitmapDitherTypeNone,
            None,
            0.0,
            WICBitmapPaletteTypeCustom,
        )?;
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(
            &converter,
            px,
            px,
            WICBitmapInterpolationModeHighQualityCubic,
        )?;
        scaler.CopyPixels(std::ptr::null(), px * 4, out)
    }
}

/// Draws the SVG `src` at `px` x `px` on a software render target over a WIC bitmap.
fn svg(wic: &IWICImagingFactory, src: &str, px: u32, out: &mut [u8]) -> windows::core::Result<()> {
    let text = preprocess(src);
    // SAFETY: Direct2D and WIC calls on objects created here and alive for the whole block; the
    // render target draws at 96 DPI so one DIP is one pixel, `BeginDraw` is paired with
    // `EndDraw`, and `out` is `px * px * 4` bytes at stride `px * 4`.
    unsafe {
        let bitmap =
            wic.CreateBitmap(px, px, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let target = factory.CreateWicBitmapRenderTarget(&bitmap, &raw const props)?;
        let ctx: ID2D1DeviceContext5 = target.cast()?;
        let stream = SHCreateMemStream(Some(text.as_bytes()))
            .ok_or_else(|| windows::core::Error::from(E_OUTOFMEMORY))?;
        #[expect(clippy::cast_precision_loss, reason = "at most CELL pixels")]
        let size = D2D_SIZE_F {
            width: px as f32,
            height: px as f32,
        };
        let doc = ctx.CreateSvgDocument(&stream, size)?;
        let clear = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        ctx.BeginDraw();
        ctx.Clear(Some(&raw const clear));
        ctx.DrawSvgDocument(&doc);
        ctx.EndDraw(None, None)?;
        bitmap.CopyPixels(std::ptr::null(), px * 4, out)
    }
}

/// Prepares an icon for Direct2D's SVG renderer: the web-only attributes (`width`/`height` of
/// `1em`, `style`, `<title>`) are removed, `currentColor` becomes the text colour, and `<mask>`
/// becomes `<clipPath>` (Direct2D has no masks; a white luminance mask is a clip path).
fn preprocess(src: &str) -> String {
    let mut s = src
        .replace(" height=\"1em\"", "")
        .replace(" width=\"1em\"", "")
        .replace(" style=\"flex:none;line-height:1\"", "")
        .replace("currentColor", MONO_COLOR);
    if let (Some(a), Some(b)) = (s.find("<title>"), s.find("</title>"))
        && a < b
    {
        s.replace_range(a..b + "</title>".len(), "");
    }
    while let Some(a) = s.find("<mask ") {
        let Some(end) = s[a..].find('>') else { break };
        let b = a + end;
        let id = s[a..b]
            .split("id=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
            .unwrap_or("")
            .to_owned();
        s.replace_range(a..=b, &format!("<clipPath id=\"{id}\">"));
    }
    s.replace("</mask>", "</clipPath>")
        .replace(" mask=\"url(", " clip-path=\"url(")
}

#[cfg(test)]
mod tests {
    use super::{CAPACITY, LogoAtlas, Slot, preprocess};
    use crate::ui::LogoId;

    #[test]
    fn preprocess_makes_icons_direct2d_friendly() {
        let out = preprocess(
            "<svg height=\"1em\" width=\"1em\" fill=\"currentColor\"><title>X</title>\
             <mask id=\"m\"><path/></mask><g mask=\"url(#m)\"/></svg>",
        );
        assert!(!out.contains("1em") && !out.contains("<title>") && !out.contains("mask"));
        assert!(out.contains("fill=\"#ededed\""));
        assert!(out.contains("<clipPath id=\"m\">") && out.contains("clip-path=\"url(#m)\""));
    }

    #[test]
    fn preprocess_survives_a_truncated_mask() {
        // An unterminated tag must not loop forever.
        let _ = preprocess("<svg><mask id=\"m\"");
    }

    #[test]
    fn least_recently_used_cell_is_reused() {
        let mut atlas = LogoAtlas::new();
        for (i, slot) in atlas.slots.iter_mut().enumerate() {
            let i = u32::try_from(i).unwrap_or(0);
            *slot = Some(Slot {
                key: (LogoId::Claude, 1 + i),
                last_used: u64::from(100 - i),
            });
        }
        assert_eq!(atlas.len(), CAPACITY);
        assert_eq!(atlas.free_cell(), CAPACITY - 1);
        atlas.invalidate();
        assert_eq!(atlas.len(), 0);
        assert_eq!(atlas.free_cell(), 0);
    }
}
