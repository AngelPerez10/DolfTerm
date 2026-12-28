//! The files of the logos, and what they need for Direct2D to draw them.

use crate::ui::LogoId;

/// Colour monochrome logos take in place of `currentColor`: the text colour of the chrome.
const MONO_COLOR: &str = "#ededed";

// lobehub icons (MIT), see `assets/logos/NOTICE.txt`.
static CLAUDE: &str = include_str!("../../../assets/logos/claude-color.svg");
static OPENAI: &str = include_str!("../../../assets/logos/openai.svg");
static GEMINI: &str = include_str!("../../../assets/logos/gemini-color.svg");
static GROK: &str = include_str!("../../../assets/logos/grok.svg");
static COPILOT: &str = include_str!("../../../assets/logos/githubcopilot.svg");
static OPENCODE: &str = include_str!("../../../assets/logos/opencode.svg");
static JUNIE: &str = include_str!("../../../assets/logos/junie-color.svg");
// Simple Icons (CC0).
static RUST: &str = include_str!("../../../assets/logos/rust.svg");
static GO: &str = include_str!("../../../assets/logos/go.svg");
static PYTHON: &str = include_str!("../../../assets/logos/python.svg");
static TYPESCRIPT: &str = include_str!("../../../assets/logos/typescript.svg");
static JAVASCRIPT: &str = include_str!("../../../assets/logos/javascript.svg");
/// `antigravity-color.svg` rendered offline by resvg: Direct2D's SVG renderer lacks `<mask>`
/// and `feGaussianBlur`. Downscaled with WIC.
pub(super) static ANTIGRAVITY_PNG: &[u8] =
    include_bytes!("../../../assets/logos/antigravity-128.png");

/// The SVG source of `id`, or `None` for logos that are not SVG files (Antigravity is a PNG,
/// the terminal glyph is drawn from primitives).
pub(super) fn svg_source(id: LogoId) -> Option<&'static str> {
    match id {
        LogoId::Claude => Some(CLAUDE),
        LogoId::OpenAi => Some(OPENAI),
        LogoId::Gemini => Some(GEMINI),
        LogoId::Grok => Some(GROK),
        LogoId::Copilot => Some(COPILOT),
        LogoId::Opencode => Some(OPENCODE),
        LogoId::Junie => Some(JUNIE),
        LogoId::Rust => Some(RUST),
        LogoId::Go => Some(GO),
        LogoId::Python => Some(PYTHON),
        LogoId::TypeScript => Some(TYPESCRIPT),
        LogoId::JavaScript => Some(JAVASCRIPT),
        LogoId::Antigravity | LogoId::Terminal => None,
    }
}

/// Prepares an icon for Direct2D's SVG renderer: the web-only attributes (`width`/`height` of
/// `1em`, `style`, `<title>`) are removed, `currentColor` becomes the text colour, and `<mask>`
/// becomes `<clipPath>` (Direct2D has no masks; a white luminance mask is a clip path).
pub(super) fn preprocess(src: &str) -> String {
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
    use super::preprocess;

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
}
