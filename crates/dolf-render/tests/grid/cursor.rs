//! The cursor and the selection.

use dolf_render::{Gpu, GpuPreference};
use dolf_term::{CellFlags, RenderFrame};

use super::golden::check_golden;
use super::support::{MARGIN, cell_max, draw, frame_of, pixel, renderer};

#[test]
fn golden_cursor_focused_and_unfocused() {
    // The cursor sits on the 'h' of "hola", so the focused block shows the glyph in black.
    let bytes = b"PS C:\\> echo hola\x1b[4D";
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let frame = frame_of(40, 3, bytes);
    let focused = draw(&gpu, &mut r, &frame, true);
    let unfocused = draw(&gpu, &mut r, &frame, false);
    check_golden("cursor_focused", &focused);
    check_golden("cursor_unfocused", &unfocused);

    // Focused: the cursor cell is #ededed (its corner pixel is never glyph coverage).
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (x, y) = ((MARGIN + 13.0 * m.width_px) as u32, MARGIN as u32);
    assert_eq!(pixel(&focused, x, y), [0xed, 0xed, 0xed, 255]);
    // Unfocused: a 1 px outline, so the corner is #ededed and the centre is not.
    assert_eq!(pixel(&unfocused, x, y), [0xed, 0xed, 0xed, 255]);
    assert_ne!(pixel(&unfocused, x + 1, y + 1), [0xed, 0xed, 0xed, 255]);
}

#[test]
fn cursor_on_a_wide_spacer_covers_both_halves() {
    // "日" fills columns 0-1; CSI D puts the cursor on column 1, its WIDE_SPACER half, which
    // has no record of its own: the cursor must still cover the whole character.
    let frame = frame_of(10, 1, "日\x1b[D".as_bytes());
    assert_eq!(frame.cursor.map(|c| (c.row, c.col)), Some((0, 1)));
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let focused = draw(&gpu, &mut r, &frame, true);
    let unfocused = draw(&gpu, &mut r, &frame, false);
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (x0, y0, cw, ch) = (
        MARGIN as u32,
        MARGIN as u32,
        m.width_px as u32,
        m.height_px as u32,
    );
    let cursor = [0xed, 0xed, 0xed, 255];
    let black = [0, 0, 0, 255];
    // Focused block: both halves recoloured (top row corners carry no glyph coverage), and
    // nothing past them.
    for x in [x0, x0 + cw - 1, x0 + cw, x0 + 2 * cw - 1] {
        assert_eq!(pixel(&focused, x, y0), cursor, "focused, x = {x}");
        assert_eq!(pixel(&focused, x, y0 + ch - 1), cursor, "focused, x = {x}");
    }
    assert_eq!(pixel(&focused, x0 + 2 * cw, y0), black);
    // Unfocused: one 1 px outline around both cells, with its right edge at the end of the
    // second cell (not at the end of the first).
    assert_eq!(pixel(&unfocused, x0, y0 + ch / 2), cursor);
    assert_eq!(pixel(&unfocused, x0 + 2 * cw - 1, y0 + ch / 2), cursor);
    assert_eq!(pixel(&unfocused, x0 + cw, y0), cursor);
    assert_eq!(pixel(&unfocused, x0 + cw, y0 + ch - 1), cursor);
    assert_ne!(pixel(&unfocused, x0 + cw - 1, y0 + ch / 2), cursor);
    assert_eq!(pixel(&unfocused, x0 + 2 * cw, y0), black);
}

#[test]
fn golden_cursor_bar_shapes() {
    // DECSCUSR 4 (steady underline) and 6 (steady beam), cursor after the text.
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let underline = draw(&gpu, &mut r, &frame_of(40, 3, b"PS C:\\> \x1b[4 q"), true);
    let beam = draw(&gpu, &mut r, &frame_of(40, 3, b"PS C:\\> \x1b[6 q"), true);
    check_golden("cursor_underline", &underline);
    check_golden("cursor_beam", &beam);

    // The goldens' 0.5 % budget (115 px here) is larger than a cursor, so check its pixels:
    // the underline fills the bottom row of cell 8, the beam its left column.
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (x0, y0, cw, ch) = (
        (MARGIN + 8.0 * m.width_px) as u32,
        MARGIN as u32,
        m.width_px as u32,
        m.height_px as u32,
    );
    let cursor = [0xed, 0xed, 0xed, 255];
    let black = [0, 0, 0, 255];
    assert_eq!(pixel(&underline, x0 + cw / 2, y0 + ch - 1), cursor);
    assert_eq!(pixel(&underline, x0, y0 + ch / 2), black);
    assert_eq!(pixel(&beam, x0, y0 + ch / 2), cursor);
    assert_eq!(pixel(&beam, x0 + cw / 2, y0 + ch - 1), black);
}

/// Frame of 10x2 ("hello" / "漢字") with columns 1..=3 of row 0 and all of row 1 selected.
fn selection_frame() -> RenderFrame {
    let mut f = frame_of(10, 2, "hello\r\n漢字".as_bytes());
    for cell in &mut f.cells[1..=3] {
        cell.flags = cell.flags | CellFlags::SELECTED;
    }
    for cell in &mut f.cells[10..20] {
        cell.flags = cell.flags | CellFlags::SELECTED;
    }
    f.cursor = None;
    f
}

#[test]
fn selection_highlight() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let img = draw(&gpu, &mut r, &selection_frame(), true);
    check_golden("selection", &img);
}

#[test]
fn selected_cell_uses_selection_background() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let img = draw(&gpu, &mut r, &selection_frame(), true);
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (x0, y0, cw, ch) = (
        MARGIN as u32,
        MARGIN as u32,
        m.width_px as u32,
        m.height_px as u32,
    );
    let sel = [0x28, 0x28, 0x2a, 255];
    let black = [0, 0, 0, 255];
    // Top-left corners carry no glyph coverage.
    assert_eq!(pixel(&img, x0 + cw, y0), sel, "selected");
    assert_eq!(pixel(&img, x0 + 3 * cw, y0), sel, "last selected");
    assert_eq!(pixel(&img, x0, y0), black, "before the selection");
    assert_eq!(pixel(&img, x0 + 4 * cw, y0), black, "after the selection");
    // Both halves of the wide character on row 1.
    assert_eq!(pixel(&img, x0, y0 + ch), sel, "wide left half");
    assert_eq!(pixel(&img, x0 + cw, y0 + ch), sel, "wide right half");
    assert_eq!(pixel(&img, x0 + 3 * cw, y0 + ch), sel, "second wide char");
    // The text keeps its colour on the selection.
    assert!(
        cell_max(&r, &img, 1, 0) > 0x78,
        "glyph is drawn over the selection"
    );
}

#[test]
fn cursor_draws_over_the_selection() {
    let mut f = selection_frame();
    f.cursor = Some(dolf_term::RenderCursor {
        row: 0,
        col: 1,
        shape: dolf_term::CursorShape::Block,
    });
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = renderer(&gpu);
    let img = draw(&gpu, &mut r, &f, true);
    let m = r.metrics();
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "cell metrics are small whole positive pixel values"
    )]
    let (x0, y0, cw) = (MARGIN as u32, MARGIN as u32, m.width_px as u32);
    assert_eq!(pixel(&img, x0 + cw, y0), [0xed, 0xed, 0xed, 255]);
}

#[test]
fn ansi_text_has_contrast_on_default_and_selected_cells() {
    fn linear(channel: u8) -> f64 {
        let c = f64::from(channel) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    fn luminance(c: dolf_term::Rgb) -> f64 {
        0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
    }

    let frame = frame_of(
        16,
        2,
        b"\x1b[30mX\x1b[31mX\x1b[32mX\x1b[33mX\x1b[34mX\x1b[35mX\x1b[36mX\x1b[37mX\
          \x1b[90mX\x1b[91mX\x1b[92mX\x1b[93mX\x1b[94mX\x1b[95mX\x1b[96mX\x1b[97mX",
    );
    for (index, cell) in frame.row(0).iter().enumerate() {
        for bg in [cell.bg, dolf_render::SELECTION_BG] {
            let contrast = (luminance(cell.fg) + 0.05) / (luminance(bg) + 0.05);
            assert!(contrast >= 4.5, "ANSI {index} on {bg:?}: {contrast}");
        }
    }
}
