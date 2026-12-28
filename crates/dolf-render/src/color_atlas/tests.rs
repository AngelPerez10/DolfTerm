use windows::Win32::Graphics::DirectWrite::{
    DWRITE_GLYPH_IMAGE_FORMATS_COLR, DWRITE_GLYPH_IMAGE_FORMATS_COLR_PAINT_TREE,
    DWRITE_GLYPH_IMAGE_FORMATS_PNG, DWRITE_GLYPH_IMAGE_FORMATS_SVG,
    DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE,
};

use super::classifier::{is_bitmap_format, wanted_formats};

#[test]
fn svg_and_paint_tree_formats_are_never_requested() {
    let f = wanted_formats().0;
    assert_eq!(f & DWRITE_GLYPH_IMAGE_FORMATS_SVG.0, 0);
    assert_eq!(f & DWRITE_GLYPH_IMAGE_FORMATS_COLR_PAINT_TREE.0, 0);
    assert_ne!(f & DWRITE_GLYPH_IMAGE_FORMATS_COLR.0, 0);
}

#[test]
fn bitmap_formats_are_told_apart_from_outlines() {
    assert!(is_bitmap_format(DWRITE_GLYPH_IMAGE_FORMATS_PNG));
    assert!(!is_bitmap_format(DWRITE_GLYPH_IMAGE_FORMATS_COLR));
    assert!(!is_bitmap_format(DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE));
}
