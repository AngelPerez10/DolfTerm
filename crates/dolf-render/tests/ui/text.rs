//! Measuring, trimming and colouring text.

use dolf_render::{Align, Color, Gpu, GpuPreference, Offscreen, RectF, TextStyle};

use super::golden::{Image, check_golden};
use super::support::{TEXT, lit_pixels, render, ui};

#[test]
fn long_text_is_trimmed_with_ellipsis() {
    let mut drawn = 0.0;
    let img = render(120, 40, 96, |c| {
        let full = c.measure("a very long tab title here", TextStyle::Body);
        assert!(full > 60.0, "{full}");
        assert!(c.measure("\u{2026}", TextStyle::Body) > 0.0);
        drawn = c.text(
            RectF {
                x: 10.0,
                y: 5.0,
                w: 60.0,
                h: 30.0,
            },
            "a very long tab title here",
            TextStyle::Body,
            TEXT,
            Align::Start,
        );
    });
    assert!(drawn > 8.0 && drawn <= 60.0, "{drawn}");
    // The ellipsis at the end of the cut text is drawn.
    let tail = RectF {
        x: 10.0 + drawn - 8.0,
        y: 5.0,
        w: 8.0,
        h: 30.0,
    };
    let lit = lit_pixels(&img, tail, 1.0);
    assert!(
        lit >= 2,
        "last 8 DIPs of the trimmed text have {lit} lit pixels"
    );
    check_golden("ui_trim", &img);
}

#[test]
fn text_never_exceeds_a_fractional_width() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = ui(&gpu);
    let target = Offscreen::new(&gpu, 200, 40).unwrap();
    r.draw(&gpu, &target, 96, |c| {
        let at = |w: f32| RectF {
            x: 0.0,
            y: 0.0,
            w,
            h: 30.0,
        };
        let title = "a very long tab title here";
        let drawn = c.text(at(60.6), title, TextStyle::Body, TEXT, Align::Start);
        assert!(drawn > 0.0 && drawn <= 60.6, "{drawn}");
        // Widths just under the natural width of a string: rounding the width up would let
        // the untrimmed text through, wider than the rectangle.
        for s in [
            "Tab",
            "Tab 1",
            "pwsh",
            "Session 42",
            "~/dev/DolfTerm",
            "Agent usage",
        ] {
            let full = c.measure(s, TextStyle::Body);
            for d in [0.05, 0.15, 0.25, 0.35, 0.45] {
                let w = full - d;
                let drawn = c.text(at(w), s, TextStyle::Body, TEXT, Align::Start);
                assert!(drawn <= w, "width {w}: drew {drawn}");
            }
        }
    })
    .unwrap();
}

/// A rectangle exactly as wide as `measure` draws the text whole: the same pixels as an
/// unbounded rectangle, no "…".
#[test]
fn text_fits_a_rectangle_of_its_measured_width() {
    let cases = [
        ("No agent", TextStyle::Body),
        ("C:/a", TextStyle::Body),
        ("Open terminal", TextStyle::BodySemi),
        ("TOKENS BY DAY", TextStyle::Label),
        ("6 models", TextStyle::Small),
        ("Agent usage", TextStyle::Title),
        ("61.3M", TextStyle::Kpi),
    ];
    for (s, style) in cases {
        let mut fitted = 0.0;
        let tight = render(300, 60, 96, |c| {
            let w = c.measure(s, style);
            assert!((w - w.round()).abs() < f32::EPSILON, "{s}: {w} not whole");
            let r = RectF {
                x: 10.0,
                y: 5.0,
                w,
                h: 50.0,
            };
            fitted = c.text(r, s, style, TEXT, Align::Start);
        });
        let wide = render(300, 60, 96, |c| {
            let r = RectF {
                x: 10.0,
                y: 5.0,
                w: 280.0,
                h: 50.0,
            };
            c.text(r, s, style, TEXT, Align::Start);
        });
        assert!(fitted > 0.0, "{s}");
        assert!(tight.rgba == wide.rgba, "{s} ({style:?}) was trimmed");
    }
}

#[test]
fn heavier_weights_are_wider() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = ui(&gpu);
    let target = Offscreen::new(&gpu, 8, 8).unwrap();
    r.draw(&gpu, &target, 96, |c| {
        let s = "Session 42";
        let body = c.measure(s, TextStyle::Body);
        let semi = c.measure(s, TextStyle::BodySemi);
        assert!(semi > body, "BodySemi {semi} vs Body {body}");
    })
    .unwrap();
}

#[test]
fn kpi_style_matches_golden() {
    let img = render(240, 60, 96, |c| {
        let kpi = c.measure("61.3M", TextStyle::Kpi);
        let title = c.measure("61.3M", TextStyle::Title);
        assert!(kpi > 2.0 * title, "Kpi {kpi} vs Title {title}");
        let drawn = c.text(
            RectF {
                x: 10.0,
                y: 5.0,
                w: 220.0,
                h: 50.0,
            },
            "61.3M 106 h",
            TextStyle::Kpi,
            TEXT,
            Align::Start,
        );
        assert!(drawn > 100.0 && drawn <= 220.0, "{drawn}");
    });
    check_golden("ui_kpi", &img);
}

#[test]
fn text_cache_is_bounded() {
    let gpu = Gpu::new(GpuPreference::Warp).unwrap();
    let mut r = ui(&gpu);
    let target = Offscreen::new(&gpu, 16, 16).unwrap();
    r.draw(&gpu, &target, 96, |c| {
        for i in 0..2000 {
            assert!(c.measure(&format!("tab {i}"), TextStyle::Body) > 0.0);
        }
    })
    .unwrap();
    let len = r.cache_len();
    assert!(len > 0 && len <= 512, "{len}");
}

/// Draws `s` in white `Body` text on black, 200 x 40 DIP at 96 DPI.
fn white_text(s: &str) -> Image {
    render(200, 40, 96, |c| {
        c.text(
            RectF {
                x: 4.0,
                y: 0.0,
                w: 192.0,
                h: 40.0,
            },
            s,
            TextStyle::Body,
            Color(0x00ff_ffff),
            Align::Start,
        );
    })
}

/// Pixels whose green channel exceeds red by more than 40, and pixels whose channels differ by
/// more than 40 (any colour at all).
fn green_and_coloured(img: &Image) -> (usize, usize) {
    let mut green = 0;
    let mut coloured = 0;
    for px in img.rgba.as_chunks::<4>().0 {
        let (r, g, b) = (i32::from(px[0]), i32::from(px[1]), i32::from(px[2]));
        if g > r + 40 {
            green += 1;
        }
        if (r - g).abs() > 40 || (g - b).abs() > 40 || (r - b).abs() > 40 {
            coloured += 1;
        }
    }
    (green, coloured)
}

#[test]
fn text_presentation_chars_use_the_text_colour() {
    // U+2733 (eight spoked asterisk) has a green colour glyph in Segoe UI Emoji; as text it
    // must take the brush colour.
    let img = white_text("\u{2733} Claude Code");
    let (green, _) = green_and_coloured(&img);
    assert_eq!(green, 0, "the asterisk was drawn as a colour emoji");
    assert!(
        lit_pixels(
            &img,
            RectF {
                x: 4.0,
                y: 0.0,
                w: 16.0,
                h: 40.0
            },
            1.0
        ) >= 10
    );
}

#[test]
fn emoji_presentation_still_draws_in_colour() {
    let (_, coloured) = green_and_coloured(&white_text("\u{1F600}"));
    assert!(coloured >= 20, "only {coloured} coloured pixels");
    let (_, coloured) = green_and_coloured(&white_text("\u{2733}\u{FE0F}"));
    assert!(
        coloured >= 20,
        "U+FE0F asks for colour; {coloured} coloured pixels"
    );
}

#[test]
fn bmp_emoji_presentation_chars_draw_in_colour() {
    // Emoji_Presentation=Yes below U+1F000: check mark button, star, high voltage.
    for s in ["\u{2705}", "\u{2B50}", "\u{26A1}"] {
        let (_, coloured) = green_and_coloured(&white_text(s));
        assert!(coloured >= 20, "{s:?}: only {coloured} coloured pixels");
    }
}
