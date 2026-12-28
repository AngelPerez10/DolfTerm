//! The GPU objects of the window.

use dolf_render::{
    FontSpec, Gpu, GpuPreference, GridRenderer, RenderError, Surface, TextSystem, UiRenderer,
};

/// The GPU objects of the window; recreated together after a device loss.
#[derive(Debug)]
pub(super) struct Gfx {
    pub(super) gpu: Gpu,
    pub(super) surface: Surface,
    pub(super) renderer: GridRenderer,
    /// The chrome, drawn with Direct2D over the grid.
    pub(super) ui: UiRenderer,
}

impl Gfx {
    pub(super) fn new(
        hwnd: isize,
        size: (u32, u32),
        text: &TextSystem,
        dpi: u32,
    ) -> Result<Gfx, RenderError> {
        let gpu = Gpu::new(GpuPreference::Hardware)?;
        let surface = Surface::for_window(&gpu, hwnd, size.0, size.1)?;
        let renderer = GridRenderer::new(&gpu, text, FontSpec::terminal(dpi))?;
        let mut ui = UiRenderer::new(&gpu, text)?;
        ui.set_dpi(dpi);
        Ok(Gfx {
            gpu,
            surface,
            renderer,
            ui,
        })
    }

    /// Whether `err` (from a call on these objects) means the device must be recreated.
    pub(super) fn is_lost(&self, err: &RenderError) -> bool {
        matches!(err, RenderError::DeviceLost) || self.gpu.check_device().is_err()
    }
}
