//! GPU rendering of the terminal grid (Direct3D 11, DXGI, DirectWrite) and of the UI canvas
//! (Direct2D).
// unsafe is permitted in this crate only; see ARCHITECTURE.md section 9.
#![allow(unsafe_code)]

mod atlas;
mod boxdraw;
mod color_atlas;
mod drivers;
mod embedded;
mod error;
mod gpu;
mod grid;
mod target;
#[cfg(feature = "test-support")]
pub mod testing;
mod text;
mod ui;

pub use drivers::{AdapterId, OtherDrivers};
pub use error::RenderError;
pub use gpu::{Gpu, GpuPreference};
pub use grid::{GridRenderer, PaneDraw, RectPx, SELECTION_BG};
pub use target::{Offscreen, RenderTarget, Surface};
pub use text::{CellMetrics, FontSpec, TextSystem};
pub use ui::{Align, Canvas, Color, LogoId, RectF, TextStyle, UiRenderer};

/// The glyph atlas is crate-private; integration tests reach it through `test-support`.
#[cfg(feature = "test-support")]
pub use atlas::{AtlasSlot, GlyphAtlas, GlyphKey};
/// The colour atlas is crate-private; integration tests reach it through `test-support`.
#[cfg(feature = "test-support")]
pub use color_atlas::{COLOR_ATLAS_CELLS, ColorAtlas};

/// Vertex shader of the grid (`shaders/grid.hlsl`, `vs_main`), compiled by `cargo xtask shaders`.
pub(crate) static GRID_VS: &[u8] = include_bytes!("../shaders/grid_vs.cso");

/// Pixel shader of the grid (`shaders/grid.hlsl`, `ps_main`), compiled by `cargo xtask shaders`.
pub(crate) static GRID_PS: &[u8] = include_bytes!("../shaders/grid_ps.cso");

#[cfg(test)]
mod tests {
    use super::{GRID_PS, GRID_VS};

    #[test]
    fn grid_shaders_are_dxbc_blobs() {
        for blob in [GRID_VS, GRID_PS] {
            assert_eq!(&blob[..4], b"DXBC");
            // Bytes 24..28 hold the total size of the container.
            let size = u32::from_le_bytes([blob[24], blob[25], blob[26], blob[27]]);
            assert_eq!(size as usize, blob.len());
        }
    }
}
