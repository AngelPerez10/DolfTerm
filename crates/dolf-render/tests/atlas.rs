//! DirectWrite cell metrics and the LRU glyph atlas (runs on WARP, no real GPU needed).

use dolf_render::{
    AtlasSlot, COLOR_ATLAS_CELLS, ColorAtlas, FontSpec, GlyphAtlas, GlyphKey, Gpu, GpuPreference,
    RenderError, TextSystem,
};

fn key(ch: char) -> GlyphKey {
    GlyphKey {
        ch,
        bold: false,
        italic: false,
        wide: false,
    }
}

/// A WARP device and an atlas of `cells` cells for the 96 DPI terminal font.
fn atlas(cells: usize) -> Result<(Gpu, GlyphAtlas), RenderError> {
    let gpu = Gpu::new(GpuPreference::Warp)?;
    let atlas =
        GlyphAtlas::with_capacity_cells(&TextSystem::new()?, &gpu, &FontSpec::terminal(96), cells)?;
    Ok((gpu, atlas))
}

/// A whole-pixel metric as an integer.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "cell metrics are small whole positive pixel values"
)]
fn whole(v: f32) -> u32 {
    v as u32
}

#[test]
fn terminal_font_spec_uses_the_spec_values() {
    assert_eq!(
        FontSpec::terminal(96),
        FontSpec {
            family: "Cascadia Mono".to_owned(),
            fallback: "Consolas".to_owned(),
            size_px: 14.0,
        }
    );
    assert!((FontSpec::terminal(144).size_px - 21.0).abs() < f32::EPSILON);
}

#[test]
fn cascadia_metrics_are_sane() {
    let ts = TextSystem::new().unwrap();
    let m = ts.cell_metrics(&FontSpec::terminal(96)).unwrap();
    assert!(m.width_px >= 7.0 && m.width_px <= 10.0, "{m:?}");
    assert!(m.height_px >= 15.0 && m.height_px <= 22.0, "{m:?}");
    assert_eq!(m.width_px.fract(), 0.0);
    assert_eq!(m.height_px.fract(), 0.0);
}

#[test]
fn all_metrics_are_whole_pixels_inside_the_cell() {
    let ts = TextSystem::new().unwrap();
    for dpi in [96, 120, 144, 168, 192] {
        let m = ts.cell_metrics(&FontSpec::terminal(dpi)).unwrap();
        for v in [
            m.width_px,
            m.height_px,
            m.baseline_px,
            m.underline_y_px,
            m.underline_h_px,
            m.strike_y_px,
        ] {
            assert_eq!(v.fract(), 0.0, "dpi {dpi}: {m:?}");
        }
        assert!(m.baseline_px > 0.0 && m.baseline_px < m.height_px, "{m:?}");
        assert!(m.underline_h_px >= 1.0, "{m:?}");
        assert!(m.underline_y_px + m.underline_h_px <= m.height_px, "{m:?}");
        assert!(m.underline_y_px >= m.baseline_px, "{m:?}");
        assert!(
            m.strike_y_px >= 0.0 && m.strike_y_px < m.baseline_px,
            "{m:?}"
        );
    }
}

#[test]
fn metrics_scale_with_dpi() {
    let ts = TextSystem::new().unwrap();
    let m1 = ts.cell_metrics(&FontSpec::terminal(96)).unwrap();
    let m2 = ts.cell_metrics(&FontSpec::terminal(192)).unwrap();
    assert!(
        (m2.width_px - 2.0 * m1.width_px).abs() <= 1.0,
        "{m1:?} {m2:?}"
    );
    assert!(
        (m2.height_px - 2.0 * m1.height_px).abs() <= 1.0,
        "{m1:?} {m2:?}"
    );
}

#[test]
fn unknown_family_uses_fallback() {
    let ts = TextSystem::new().unwrap();
    let font = FontSpec {
        family: "NoSuchFont-xyz".to_owned(),
        fallback: "Consolas".to_owned(),
        size_px: 14.0,
    };
    let m = ts.cell_metrics(&font).unwrap();
    let consolas = FontSpec {
        family: "Consolas".to_owned(),
        ..font
    };
    assert_eq!(m, ts.cell_metrics(&consolas).unwrap());
}

#[test]
fn no_family_available_is_font_unavailable() {
    let ts = TextSystem::new().unwrap();
    let font = FontSpec {
        family: "NoSuchFont-xyz".to_owned(),
        fallback: "NoSuchFont-abc".to_owned(),
        size_px: 14.0,
    };
    assert!(matches!(
        ts.cell_metrics(&font),
        Err(RenderError::FontUnavailable)
    ));
}

#[test]
fn invalid_size_is_rejected() {
    let ts = TextSystem::new().unwrap();
    for size_px in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        let font = FontSpec {
            size_px,
            ..FontSpec::terminal(96)
        };
        assert!(
            matches!(
                ts.cell_metrics(&font),
                Err(RenderError::Hresult(0x8007_0057))
            ),
            "{size_px}"
        );
    }
}

#[test]
fn same_glyph_reuses_its_slot() {
    let (_gpu, mut a) = atlas(16).unwrap();
    let s1 = a.get_or_insert(key('a')).unwrap();
    let s2 = a.get_or_insert(key('a')).unwrap();
    assert_eq!(s1, s2);
    assert_eq!(s1.width_cells, 1);
    assert_eq!(a.len(), 1);
    assert_eq!(a.capacity(), 16);
}

#[test]
fn style_and_width_are_part_of_the_key() {
    let (_gpu, mut a) = atlas(16).unwrap();
    let plain = a.get_or_insert(key('a')).unwrap();
    let bold = a
        .get_or_insert(GlyphKey {
            bold: true,
            ..key('a')
        })
        .unwrap();
    let italic = a
        .get_or_insert(GlyphKey {
            italic: true,
            ..key('a')
        })
        .unwrap();
    assert_ne!(plain, bold);
    assert_ne!(plain, italic);
    assert_ne!(bold, italic);
    assert_eq!(a.len(), 3);
}

#[test]
fn full_atlas_evicts_least_recently_used() {
    let (_gpu, mut a) = atlas(4).unwrap();
    let slots: Vec<AtlasSlot> = "abcd"
        .chars()
        .map(|c| a.get_or_insert(key(c)).unwrap())
        .collect();
    a.begin_frame();
    for (i, c) in "bcd".chars().enumerate() {
        assert_eq!(a.get_or_insert(key(c)).unwrap(), slots[i + 1]);
    }
    let e = a.get_or_insert(key('e')).unwrap();
    assert_eq!(e, slots[0], "'e' takes the slot of the evicted 'a'");
    assert_eq!(a.len(), 4);
    for (i, c) in "bcd".chars().enumerate() {
        assert_eq!(a.get_or_insert(key(c)).unwrap(), slots[i + 1]);
    }
    assert_eq!(a.len(), 4);
    // 'a' is gone: inserting it again must evict something, never clear the atlas.
    a.begin_frame();
    a.get_or_insert(key('a')).unwrap();
    assert_eq!(a.len(), 4);
}

#[test]
fn atlas_full_of_current_frame_glyphs_fails_without_evicting() {
    let (_gpu, mut a) = atlas(2).unwrap();
    let x = a.get_or_insert(key('x')).unwrap();
    let y = a.get_or_insert(key('y')).unwrap();
    // Every slot holds a glyph used in this frame.
    assert!(matches!(
        a.get_or_insert(key('z')),
        Err(RenderError::AtlasFull)
    ));
    assert_eq!(a.get_or_insert(key('x')).unwrap(), x);
    assert_eq!(a.get_or_insert(key('y')).unwrap(), y);
    assert_eq!(a.len(), 2);
}

#[test]
fn wide_glyph_takes_two_cells() {
    let (_gpu, mut a) = atlas(4096).unwrap();
    let narrow = a.get_or_insert(key('a')).unwrap();
    let wide = a
        .get_or_insert(GlyphKey {
            wide: true,
            ..key('日')
        })
        .unwrap();
    assert_eq!(wide.width_cells, 2);
    // The two cells of the wide slot do not overlap the narrow slot.
    assert!(narrow.y != wide.y || narrow.x < wide.x || narrow.x > wide.x + 1);
    assert_eq!(a.len(), 2);
}

#[test]
fn wide_glyph_evicts_a_whole_pair_of_cells() {
    // 4 cells laid out as 2x2: a wide glyph needs two cells of the same row.
    let (_gpu, mut a) = atlas(4).unwrap();
    for c in "abcd".chars() {
        a.get_or_insert(key(c)).unwrap();
    }
    a.begin_frame();
    let wide = a
        .get_or_insert(GlyphKey {
            wide: true,
            ..key('日')
        })
        .unwrap();
    assert_eq!(wide.width_cells, 2);
    assert_eq!(a.len(), 3, "two narrow glyphs evicted, one wide added");
}

#[test]
fn slots_lie_inside_the_atlas() {
    let (_gpu, mut a) = atlas(64).unwrap();
    let metrics = a.cell_metrics();
    let (width, height) = a.size_px();
    for ch in ('!'..='~').take(60) {
        let slot = a.get_or_insert(key(ch)).unwrap();
        let right = (u32::from(slot.x) + u32::from(slot.width_cells)) * whole(metrics.width_px);
        let bottom = (u32::from(slot.y) + 1) * whole(metrics.height_px);
        assert!(right <= width && bottom <= height, "{slot:?}");
    }
}

#[test]
fn flush_rasterises_grayscale_white_on_black() {
    let (gpu, mut a) = atlas(16).unwrap();
    let m = a.cell_metrics();
    let slot_a = a.get_or_insert(key('a')).unwrap();
    let slot_wide = a
        .get_or_insert(GlyphKey {
            wide: true,
            ..key('日')
        })
        .unwrap();
    a.flush(&gpu).unwrap();
    let (w, h) = a.size_px();
    let px = a.read_rgba(&gpu).unwrap();
    assert_eq!(px.len(), (w * h * 4) as usize);
    // Grayscale coverage: r == g == b everywhere.
    assert!(
        px.as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[0] == p[1] && p[1] == p[2])
    );
    let ink = |slot: AtlasSlot| -> u32 {
        let (cw, ch) = (whole(m.width_px), whole(m.height_px));
        let mut sum = 0;
        for y in u32::from(slot.y) * ch..(u32::from(slot.y) + 1) * ch {
            for x in u32::from(slot.x) * cw..(u32::from(slot.x) + u32::from(slot.width_cells)) * cw
            {
                sum += u32::from(px[((y * w + x) * 4) as usize]);
            }
        }
        sum
    };
    assert!(ink(slot_a) > 0, "'a' was drawn");
    // The CJK glyph comes from a system fallback font and is wider than one cell.
    assert!(ink(slot_wide) > ink(slot_a), "'日' was drawn via fallback");
}

#[test]
fn atlas_rejects_a_foreign_gpu() {
    let (_gpu, mut a) = atlas(16).unwrap();
    a.get_or_insert(key('a')).unwrap();
    let other = Gpu::new(GpuPreference::Warp).unwrap();
    assert!(matches!(
        a.flush(&other),
        Err(RenderError::Hresult(0x8007_0057))
    ));
    assert!(matches!(
        a.read_rgba(&other),
        Err(RenderError::Hresult(0x8007_0057))
    ));
}

#[test]
fn invalid_capacity_is_rejected() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let ts = TextSystem::new().unwrap();
    for cells in [0, 100_000_000] {
        assert!(
            matches!(
                GlyphAtlas::with_capacity_cells(&ts, &gpu, &FontSpec::terminal(96), cells),
                Err(RenderError::Hresult(0x8007_0057))
            ),
            "{cells}"
        );
    }
}

#[test]
fn default_atlas_has_room_for_a_screen_of_glyphs() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let ts = TextSystem::new().unwrap();
    let a = GlyphAtlas::new(&ts, &gpu, &FontSpec::terminal(96)).unwrap();
    assert_eq!(a.capacity(), 4096);
    assert!(a.is_empty());
}

/// Total coverage (red channel) of `slot` in an atlas image of width `w`.
fn ink(px: &[u8], w: u32, cell: (u32, u32), slot: AtlasSlot) -> u32 {
    let (cw, ch) = cell;
    let mut sum = 0;
    for y in u32::from(slot.y) * ch..(u32::from(slot.y) + 1) * ch {
        for x in u32::from(slot.x) * cw..(u32::from(slot.x) + u32::from(slot.width_cells)) * cw {
            sum += u32::from(px[((y * w + x) * 4) as usize]);
        }
    }
    sum
}

#[test]
fn wide_glyph_in_single_column_atlas() {
    // A one-cell atlas grows to two cells (two columns) instead of failing.
    let (gpu, mut a) = atlas(1).unwrap();
    assert_eq!(a.capacity(), 2);
    let slot = a
        .get_or_insert(GlyphKey {
            wide: true,
            ..key('漢')
        })
        .unwrap();
    assert_eq!(slot.width_cells, 2);
    assert_eq!((slot.x, slot.y), (0, 0));
    a.flush(&gpu).unwrap();
}

#[test]
fn fallback_glyph_comes_from_another_family() {
    let ts = TextSystem::new().unwrap();
    let font = FontSpec::terminal(96);
    // Cascadia Mono really lacks the character, and has the reference digit.
    assert!(!ts.has_glyph(&font, '漢').unwrap());
    assert!(ts.has_glyph(&font, '0').unwrap());
    let (gpu, mut a) = atlas(16).unwrap();
    let m = a.cell_metrics();
    let slot = a
        .get_or_insert(GlyphKey {
            wide: true,
            ..key('漢')
        })
        .unwrap();
    a.flush(&gpu).unwrap();
    let (w, _) = a.size_px();
    let px = a.read_rgba(&gpu).unwrap();
    let cell = (whole(m.width_px), whole(m.height_px));
    assert!(
        ink(&px, w, cell, slot) > 255 * 10,
        "'漢' drawn by a fallback family"
    );
}

/// The colour atlas for the 96 DPI terminal font.
fn color_atlas() -> Result<(Gpu, ColorAtlas), RenderError> {
    let gpu = Gpu::new(GpuPreference::Warp)?;
    let a = ColorAtlas::new(&TextSystem::new()?, &gpu, &FontSpec::terminal(96))?;
    Ok((gpu, a))
}

fn emoji(i: u32) -> GlyphKey {
    GlyphKey {
        wide: true,
        // U+1F300..U+1F409: pictographs that Segoe UI Emoji draws in colour.
        ..key(char::from_u32(0x1f300 + i).unwrap_or('😀'))
    }
}

#[test]
fn color_atlas_evicts_when_full() {
    let (gpu, mut a) = color_atlas().unwrap();
    assert_eq!(a.capacity(), COLOR_ATLAS_CELLS);
    let n = u32::try_from(COLOR_ATLAS_CELLS).unwrap() + 10;
    let mut keys = std::collections::HashSet::new();
    for i in 0..n {
        a.begin_frame();
        let k = emoji(i);
        keys.insert(k.ch);
        let slot = a.get_or_insert(k).unwrap();
        assert_eq!(slot.width_cells, 2);
        assert!(a.len() <= a.capacity(), "{} > {}", a.len(), a.capacity());
    }
    assert_eq!(keys.len(), n as usize, "distinct emoji");
    assert_eq!(a.len(), COLOR_ATLAS_CELLS);
    a.flush(&gpu).unwrap();
}

#[test]
fn color_atlas_draws_premultiplied_colour() {
    let (gpu, mut a) = color_atlas().unwrap();
    let slot = a
        .get_or_insert(GlyphKey {
            wide: true,
            ..key('😀')
        })
        .unwrap();
    a.flush(&gpu).unwrap();
    let (w, _) = a.size_px();
    let (cw, ch) = a.cell_px();
    let px = a.read_rgba(&gpu).unwrap();
    let mut coloured = 0;
    for y in u32::from(slot.y) * ch..(u32::from(slot.y) + 1) * ch {
        for x in u32::from(slot.x) * cw..(u32::from(slot.x) + 2) * cw {
            let p = &px[((y * w + x) * 4) as usize..][..4];
            // Premultiplied: no channel exceeds alpha.
            assert!(
                p[0] <= p[3] && p[1] <= p[3] && p[2] <= p[3],
                "{p:?} at {x},{y}"
            );
            let (max, min) = (p[..3].iter().max().unwrap(), p[..3].iter().min().unwrap());
            if max - min > 60 {
                coloured += 1;
            }
        }
    }
    assert!(coloured > 20, "only {coloured} saturated pixels");
}

#[test]
fn evicted_box_glyph_slot_is_redrawn() {
    // Two cells: 'a' and 'b' fill them; in the next frame 'b' is used again, so '▒' evicts 'a'
    // and must overwrite its whole slot with its uniform half coverage (the font's own '▒' is a
    // dot pattern).
    let (gpu, mut a) = atlas(2).unwrap();
    let m = a.cell_metrics();
    let slot_a = a.get_or_insert(key('a')).unwrap();
    a.get_or_insert(key('b')).unwrap();
    a.flush(&gpu).unwrap();
    a.begin_frame();
    a.get_or_insert(key('b')).unwrap();
    let slot = a.get_or_insert(key('▒')).unwrap();
    assert_eq!(slot, slot_a, "'▒' takes the slot of the evicted 'a'");
    a.flush(&gpu).unwrap();
    let (w, _) = a.size_px();
    let px = a.read_rgba(&gpu).unwrap();
    let (cw, ch) = (whole(m.width_px), whole(m.height_px));
    for y in u32::from(slot.y) * ch..(u32::from(slot.y) + 1) * ch {
        for x in u32::from(slot.x) * cw..(u32::from(slot.x) + 1) * cw {
            let p = &px[((y * w + x) * 4) as usize..][..4];
            assert_eq!(p, [128, 128, 128, 255], "pixel {x},{y}");
        }
    }
}
