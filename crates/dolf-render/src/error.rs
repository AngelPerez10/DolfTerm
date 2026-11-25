/// Errors of the GPU renderer.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// The device was removed or reset; the caller recreates the GPU objects.
    #[error("GPU device lost")]
    DeviceLost,
    /// A Direct3D/DXGI/DirectWrite call returned this failing HRESULT.
    #[error("graphics call failed: 0x{0:08x}")]
    Hresult(u32),
    /// Neither the requested font family nor its fallback is installed.
    #[error("font not available")]
    FontUnavailable,
    /// Every glyph atlas slot holds a glyph used in the current frame, so none can be evicted;
    /// the atlas is unchanged and the cell is drawn without its glyph.
    #[error("glyph atlas full")]
    AtlasFull,
}

#[cfg(test)]
mod tests {
    use super::RenderError;

    #[test]
    fn messages_are_stable() {
        assert_eq!(RenderError::DeviceLost.to_string(), "GPU device lost");
        assert_eq!(
            RenderError::Hresult(0x887A_0005).to_string(),
            "graphics call failed: 0x887a0005"
        );
        assert_eq!(
            RenderError::FontUnavailable.to_string(),
            "font not available"
        );
        assert_eq!(RenderError::AtlasFull.to_string(), "glyph atlas full");
    }
}
