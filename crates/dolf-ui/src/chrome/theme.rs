//! Colours, sizes and glyphs of the window chrome, from the prototype. Every size is in DIPs.

use dolf_render::Color;

// --- Colours -------------------------------------------------------------------------------

/// Background of the terminal and content views.
pub const BG: Color = Color(0x0000_0000);
/// Raised surfaces, from the lowest to the highest.
pub const SURFACE_1: Color = Color(0x000d_0d0d);
pub(crate) const CONTROL_INSET: Color = Color(0x0008_0809);
pub const SURFACE_2: Color = Color(0x0019_191a);
pub const SURFACE_3: Color = Color(0x001f_1f1f);
/// Hairlines and separators.
pub const HAIRLINE: Color = Color(0x001a_1a1a);
/// The 1 px line between two split panes (E12).
pub const PANE_SEPARATOR: Color = Color(0x0026_2626);
/// Primary text.
pub const TEXT: Color = Color(0x00ed_eded);
/// Secondary text.
pub const TEXT_SECONDARY: Color = Color(0x0096_9699);
/// Icons and the text of an inactive tab.
pub const ICON: Color = Color(0x00af_afb2);
/// The `DolfTerm` label next to the sidebar button.
pub const LABEL: Color = Color(0x00cf_cfcf);
/// Disabled symbols and the faint dots of the working indicator.
pub const DISABLED: Color = Color(0x0052_5254);
/// Disabled labels stay readable on dark surfaces.
pub(crate) const MUTED_LABEL: Color = Color(0x0082_8284);
pub(crate) const SESSION_ACTIVE: Color = Color(0x0024_2425);
pub(crate) const SESSION_TEXT: Color = Color(0x00de_dee0);
pub(crate) const SESSION_META: Color = Color(0x00a2_a2a4);
pub(crate) const GLYPH_EDIT: char = '\u{E70F}';
pub(crate) const GLYPH_FOLDER: char = '\u{E8B7}';
/// Fill of the active tab.
pub const TAB_ACTIVE: Color = Color(0x0024_2425);
/// Fill of a tab under the pointer.
pub const TAB_HOVER: Color = Color(0x001b_1b1d);
/// Fill of a caption button under the pointer.
pub const CAPTION_HOVER: Color = Color(0x001a_1a1a);
/// Fill of the close button under the pointer.
pub const CLOSE_HOVER: Color = Color(0x00c4_2b1c);
/// Glyph of the close button under the pointer.
pub const CLOSE_GLYPH_HOVER: Color = Color(0x00ff_ffff);
/// Caption glyphs while the window is not focused.
pub const CAPTION_UNFOCUSED: Color = Color(0x005a_5a5a);
/// Border of the unfocused search box.
pub const SEARCH_BORDER: Color = Color(0x001c_1c1c);
/// Border of the key chip in the search box.
pub const CHIP_BORDER: Color = Color(0x002a_2a2a);
/// Border of the search bar over a terminal.
pub const BAR_BORDER: Color = Color(0x0033_3333);
/// Fill of the selected text of a text field.
pub const FIELD_SELECTION: Color = Color(0x0048_484a);
/// Accent for actions and notifications.
pub const ACCENT: Color = Color(0x004c_9ffe);
/// What changed in a repository: files, added lines and removed lines.
pub const CHANGED_FILES: Color = Color(0x00fa_cc15);
pub const ADDED_LINES: Color = Color(0x004a_de80);
pub const REMOVED_LINES: Color = Color(0x00f8_7171);
/// A session whose agent finished: the dot on its logo and its `Done` subtitle (#4ADE80).
pub const DONE_GREEN: Color = Color(0x004a_de80);

/// Active Agent usage icon: fill and glyph.
pub const USAGE_ACTIVE_BG: Color = Color(0x0024_2425);
pub const USAGE_ACTIVE_GLYPH: Color = TEXT;
pub(crate) const WORKING_TEXT: Color = SESSION_META;

// --- Agent usage view ----------------------------------------------------------------------

pub(crate) const USAGE_BG: Color = Color(0x000a_0c0f);
pub const CARD_BG: Color = Color(0x0012_161b);
pub const CARD_STROKE: Color = Color(0x0027_2c33);
pub(crate) const USAGE_TRACK: Color = Color(0x0029_3039);
pub(crate) const USAGE_AXIS: Color = Color(0x0052_5b68);
pub(crate) const USAGE_ACTIVE: Color = Color(0x0030_3239);
pub(crate) const USAGE_MUTED: Color = Color(0x00a7_adb8);
pub(crate) const USAGE_LABEL: Color = Color(0x00b3_c0d0);
/// Shared by the Agent usage charts and the sidebar's seven-day usage popover.
pub const INPUT_BAR: Color = Color(0x0078_b9ff);
pub const OUTPUT_BAR: Color = Color(0x00b4_a0ff);
/// A plan window with at least 90% spent.
pub(crate) const USAGE_WARNING: Color = Color(0x00ff_ca69);
pub(crate) const USAGE_MINI: Color = Color(0x0075_8399);
pub const MINI_BAR: Color = Color(0x006d_7177);
pub const AGENT_BAR: Color = Color(0x008a_8a8a);
/// Warning accent in the permission picker.
pub const LIMIT_HIGH: Color = Color(0x00f5_a524);
/// Heat map, from fewer to more.
pub const HEAT: [Color; 6] = [
    Color(0x0020_2730),
    Color(0x0026_486c),
    Color(0x002f_6093),
    Color(0x0036_7bbb),
    Color(0x0055_9fec),
    Color(0x009b_cbff),
];
pub const DELTA_BG: Color = Color(0x000f_2418);
pub const DELTA_FG: Color = Color(0x004a_de80);
/// The card with the limits of an agent.
pub const METER_BG: Color = Color(0x000a_0a0a);
pub const METER_STROKE: Color = Color(0x0026_2626);
pub const TOOLTIP_BG: Color = Color(0x0016_1616);
pub const TOOLTIP_STROKE: Color = Color(0x003e_3e40);
pub const ROW_HOVER: Color = Color(0x001c_1c1e);
/// Fill of the New session Open terminal button under the pointer.
pub const OPEN_HOVER: Color = Color(0x002a_2a2a);
pub const PROVIDER_ANTHROPIC: Color = Color(0x00f0_9a73);
pub const PROVIDER_OPENAI: Color = Color(0x0057_d6b3);
pub const PROVIDER_GOOGLE: Color = Color(0x0075_abff);
pub const PROVIDER_OTHER: Color = Color(0x008a_8a8a);

// --- Sizes ---------------------------------------------------------------------------------

/// Height of the title bar.
pub const TITLE_BAR_H: f32 = 44.0;
/// Height of the header of a pane, with the hairline under it.
pub const PANE_HEADER_H: f32 = 32.0;
/// The button under the pointer in the header of a pane, which may be as light as [`TAB_ACTIVE`].
pub const PANE_BUTTON_HOVER: Color = Color(0x003a_3a3c);
/// Width of the open sidebar; a 1 DIP separator follows it.
pub const SIDEBAR_W: f32 = 280.0;
/// Width of a caption button (its height is [`TITLE_BAR_H`]).
pub const CAPTION_BTN_W: f32 = 46.0;
/// Widest a tab gets.
pub const TAB_MAX_W: f32 = 200.0;
/// Narrowest a tab gets; tabs that do not fit at this width are not drawn.
pub const TAB_MIN_W: f32 = 100.0;
/// Width of the new-tab button (its height is [`TITLE_BAR_H`]).
pub const PLUS_W: f32 = 36.0;
/// Side of a square icon button (the right icons and the sidebar button).
pub const RIGHT_ICON: f32 = 32.0;

/// Width of the vertical separators (after each tab and after the sidebar).
pub const SEPARATOR_W: f32 = 1.0;
/// Left edge of the sidebar button.
pub const SIDEBAR_TOGGLE_X: f32 = 12.0;
/// Left edge of the `DolfTerm` label, and of the tabs with the sidebar closed.
pub const AFTER_TOGGLE_X: f32 = 52.0;
/// Free space between the new-tab button and the right icons, and between the right icons and
/// the caption buttons (it drags the window).
pub const RIGHT_GAP: f32 = 8.0;
/// Offset of the tab logo from the left edge of the tab.
pub const TAB_LOGO_X: f32 = 14.0;
/// Side of the tab logo.
pub const TAB_LOGO: f32 = 16.0;
/// Offset of the tab title from the left edge of the tab.
pub const TAB_TITLE_X: f32 = 38.0;
/// Side of the square that holds a tab's close glyph.
pub const TAB_CLOSE: f32 = 24.0;
/// Space between the close square and the right edge of the tab.
pub const TAB_CLOSE_PAD: f32 = 8.0;
/// Diameter of the bell dot, and the space after it.
pub const BELL_DOT: f32 = 6.0;
/// Side of the hover fill of the new-tab button.
pub const PLUS_HOVER: f32 = 28.0;
/// Corner radius of the hover fill of the icon buttons.
pub const ICON_RADIUS: f32 = 6.0;
/// Corner radius of the hover fill of a tab's close square.
pub const TAB_CLOSE_RADIUS: f32 = 4.0;

// --- Glyphs (Segoe Fluent Icons) -----------------------------------------------------------

pub const GLYPH_MINIMIZE: char = '\u{E921}';
pub const GLYPH_MAXIMIZE: char = '\u{E922}';
pub const GLYPH_RESTORE: char = '\u{E923}';
pub const GLYPH_CLOSE: char = '\u{E8BB}';
pub const GLYPH_ADD: char = '\u{E710}';
/// Chevrons: the next match (older, up) and the previous one (newer, down).
pub const GLYPH_UP: char = '\u{E70E}';
pub const GLYPH_DOWN: char = '\u{E70D}';
pub const GLYPH_SIDEBAR: char = '\u{E700}';
pub const GLYPH_CHART: char = '\u{E9D2}';

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(color: Color) -> f64 {
        let [_, r, g, b] = color.0.to_be_bytes();
        let linear = |channel: u8| {
            let c = f64::from(channel) / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    }

    #[test]
    fn labels_retain_contrast_on_their_darkest_and_lightest_surfaces() {
        for (fg, bg) in [
            (MUTED_LABEL, BG),
            (MUTED_LABEL, CONTROL_INSET),
            (SESSION_META, SURFACE_2),
            (SESSION_META, SURFACE_1),
            (MUTED_LABEL, SURFACE_1),
            (MUTED_LABEL, TOOLTIP_BG),
            (TEXT_SECONDARY, CARD_BG),
            (USAGE_MUTED, CARD_BG),
            (USAGE_MUTED, ROW_HOVER),
            (USAGE_LABEL, USAGE_BG),
            (TEXT, USAGE_ACTIVE),
            (INPUT_BAR, CARD_BG),
            (OUTPUT_BAR, CARD_BG),
            (USAGE_WARNING, CARD_BG),
            (TEXT_SECONDARY, OPEN_HOVER),
            (TEXT_SECONDARY, SESSION_ACTIVE),
            (TEXT_SECONDARY, ROW_HOVER),
            (ICON, TAB_HOVER),
            (TEXT, TAB_ACTIVE),
            (TEXT, FIELD_SELECTION),
            (LABEL, SURFACE_3),
            (SESSION_META, SESSION_ACTIVE),
            (SESSION_TEXT, TAB_HOVER),
            (WORKING_TEXT, SESSION_ACTIVE),
            (DONE_GREEN, SESSION_ACTIVE),
            (DELTA_FG, DELTA_BG),
            (OUTPUT_BAR, BG),
            (ICON, TAB_ACTIVE),
            (ICON, OPEN_HOVER),
            (TEXT, PANE_BUTTON_HOVER),
            (LABEL, TAB_ACTIVE),
            (LABEL, SURFACE_1),
            (TEXT_SECONDARY, TAB_ACTIVE),
            (TEXT_SECONDARY, SURFACE_1),
            (CHANGED_FILES, TAB_ACTIVE),
            (CHANGED_FILES, SURFACE_1),
            (ADDED_LINES, TAB_ACTIVE),
            (ADDED_LINES, SURFACE_1),
            (REMOVED_LINES, TAB_ACTIVE),
            (REMOVED_LINES, SURFACE_1),
        ] {
            let contrast = (luminance(fg) + 0.05) / (luminance(bg) + 0.05);
            assert!(contrast >= 4.5, "{fg:?} on {bg:?}: {contrast}");
        }
        assert!(
            HEAT.windows(2)
                .all(|pair| luminance(pair[0]) < luminance(pair[1]))
        );
        assert!(luminance(DISABLED) < luminance(MUTED_LABEL));
        assert!(luminance(MUTED_LABEL) < luminance(TEXT_SECONDARY));
    }
}
