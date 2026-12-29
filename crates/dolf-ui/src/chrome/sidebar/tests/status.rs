//! A row with an agent: its logo, its mark, its subtitle and its title.

use dolf_render::Color;
use dolf_render::{LogoId, RectF, TextStyle};

use super::{center, draw, near, row_rect, state};
use crate::chrome::ChromeState;
use crate::chrome::recorder::{Op, RecordingCanvas};
use crate::chrome::sidebar::*;
use crate::chrome::theme::TEXT_SECONDARY;
use crate::chrome::theme::{DISABLED, SESSION_ACTIVE};
use crate::chrome::theme::{LIMIT_HIGH, TEXT, WORKING_TEXT};

/// Green of the `Done` dot and subtitle (#4ADE80).
const GREEN: Color = Color(0x004a_de80);

/// One `dev` row for tab 0 (active) with `logo`, `status` and `title`.
fn status_state(logo: LogoId, status: RowStatus, title: &str) -> ChromeState {
    let mut s = state(&["dev"], 0);
    s.sidebar.rows[0].logo = logo;
    s.sidebar.rows[0].status = status;
    s.sidebar.rows[0].title = title.to_owned();
    s
}

/// The logo rectangle of the row `r`.
fn logo_rect(r: RectF) -> RectF {
    RectF {
        x: r.x + ROW_LOGO_X,
        y: r.y + (r.h - LOGO) / 2.0,
        w: LOGO,
        h: LOGO,
    }
}

/// The 8 DIP status square of the row `r`: its top-right corner is the logo's, moved 3 DIP
/// right and 3 DIP up.
fn overlay_rect(r: RectF) -> RectF {
    let logo = logo_rect(r);
    RectF {
        x: logo.x + logo.w - 8.0 + 3.0,
        y: logo.y - 3.0,
        w: 8.0,
        h: 8.0,
    }
}

fn inside(inner: RectF, outer: RectF) -> bool {
    inner.x >= outer.x - 1e-3
        && inner.y >= outer.y - 1e-3
        && inner.x + inner.w <= outer.x + outer.w + 1e-3
        && inner.y + inner.h <= outer.y + outer.h + 1e-3
}

/// The `text` calls inside the row `row` that drew `s` (the segmented control also says
/// `Working`).
fn row_texts<'a>(c: &'a RecordingCanvas, row: RectF, s: &'a str) -> Vec<&'a Op> {
    c.texts_of(s)
        .filter(|op| matches!(op, Op::Text { r, .. } if inside(*r, row)))
        .collect()
}

/// The rectangle, colour and style of the only `text` call inside `row` that drew `s`.
fn text_of(c: &RecordingCanvas, row: RectF, s: &str) -> (RectF, Color, TextStyle) {
    let all = row_texts(c, row, s);
    assert_eq!(all.len(), 1, "{s}");
    let Op::Text { r, c, style, .. } = all[0] else {
        unreachable!()
    };
    (*r, *c, *style)
}

#[test]
fn agent_row_draws_its_logo() {
    let s = status_state(LogoId::Claude, RowStatus::None, "Claude Code");
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    assert!(
        c.ops
            .iter()
            .any(|op| matches!(op, Op::Logo { id: LogoId::Claude, r } if *r == logo_rect(rect)))
    );
}

#[test]
fn working_row_has_subtitle_and_spinner() {
    let s = status_state(
        LogoId::Claude,
        RowStatus::Working { phase: 2 },
        "Claude Code",
    );
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    let (sub, col, style) = text_of(&c, rect, "Working");
    assert_eq!((col, style), (WORKING_TEXT, TextStyle::Small));
    assert!(near(sub.x, rect.x + ROW_TITLE_X) && near(sub.y, rect.y + 23.0) && near(sub.h, 16.0));
    let (title, _, _) = text_of(&c, rect, "Claude Code");
    assert!(near(title.x, sub.x) && near(title.y, rect.y + 4.0) && near(title.h, 18.0));
    let (age, _, _) = text_of(&c, rect, "now");
    assert!(near(center(title).1, center(age).1));
    assert!(c.ops.iter().any(|op| matches!(op, Op::Logo { id: LogoId::Claude, r } if inside(*r, rect) && near(center(*r).1,center(title).1))));
    let zone = overlay_rect(RectF {
        y: rect.y + 4.0,
        h: 18.0,
        ..rect
    });
    let dots: Vec<(RectF, Color)> = c.fills().filter(|(r, _)| inside(*r, zone)).collect();
    assert_eq!(dots.len(), 8, "{dots:?}");
    for (k, (r, col)) in dots.iter().enumerate() {
        assert!(near(r.w, 2.0) && near(r.h, 2.0), "{r:?}");
        let want = match k {
            2 => TEXT,
            1 => TEXT_SECONDARY,
            _ => DISABLED,
        };
        assert_eq!(*col, want, "dot {k}");
    }
    assert_eq!(row_texts(&c, rect, "Done").len(), 0);
    // Under the dots, a 10 DIP disc in the row's fill (the row is active), centred on the
    // status square, drawn before them.
    let centre = center(zone);
    let disc = c.ops.iter().position(|op| {
        matches!(*op,
        Op::FillRoundRect { r, c, .. } if c == SESSION_ACTIVE && near(r.w, 10.0) && near(r.h, 10.0)
            && near(center(r).0, centre.0) && near(center(r).1, centre.1))
    });
    let first_dot = c.ops.iter().position(|op| {
        matches!(*op,
        Op::FillRoundRect { r, .. } if near(r.w, 2.0))
    });
    assert!(disc.expect("disc") < first_dot.expect("dot"));
}

#[test]
fn working_phase_wraps_around() {
    let s = status_state(
        LogoId::Claude,
        RowStatus::Working { phase: 0 },
        "Claude Code",
    );
    let (l, c) = draw(&s);
    let row = row_rect(&l, &s, 0).expect("row");
    let zone = overlay_rect(RectF {
        y: row.y + 4.0,
        h: 18.0,
        ..row
    });
    let cols: Vec<Color> = c
        .fills()
        .filter(|(r, _)| inside(*r, zone))
        .map(|(_, col)| col)
        .collect();
    assert_eq!(cols.len(), 8);
    assert_eq!((cols[0], cols[7]), (TEXT, TEXT_SECONDARY));
}

#[test]
fn done_row_is_green() {
    let s = status_state(LogoId::Claude, RowStatus::Done, "Claude Code");
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    let (sub, col, style) = text_of(&c, rect, "Done");
    assert_eq!((col, style), (GREEN, TextStyle::Small));
    assert!(near(sub.y, rect.y + 23.0) && near(sub.h, 16.0));
    let (dot_at, dot, radius) = c
        .ops
        .iter()
        .enumerate()
        .find_map(|(i, op)| match *op {
            Op::FillRoundRect { r, radius, c } if c == GREEN => Some((i, r, radius)),
            _ => None,
        })
        .expect("green dot");
    assert!(near(dot.w, 7.0) && near(dot.h, 7.0) && near(radius, 3.5));
    assert!(inside(
        dot,
        overlay_rect(RectF {
            y: rect.y + 4.0,
            h: 18.0,
            ..rect
        })
    ));
    // Under it, a 1 DIP ring in the row's fill (the row is active), drawn before the dot.
    let ring_at = c.ops.iter().position(|op| {
        matches!(*op,
        Op::FillRoundRect { r, c, .. } if c == SESSION_ACTIVE && near(r.w, 9.0)
            && near(r.x, dot.x - 1.0) && near(r.y, dot.y - 1.0))
    });
    assert!(
        ring_at.is_some_and(|i| i < dot_at),
        "ring at {ring_at:?}, dot at {dot_at}"
    );
    assert_eq!(row_texts(&c, rect, "Working").len(), 0);
}

#[test]
fn plain_row_is_unchanged() {
    let s = status_state(LogoId::Terminal, RowStatus::None, "session 0");
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    assert!(row_texts(&c, rect, "Working").is_empty() && row_texts(&c, rect, "Done").is_empty());
    let (title, _, style) = text_of(&c, rect, "session 0");
    assert_eq!(style, TextStyle::Body);
    assert!(near(title.y, rect.y) && near(title.h, rect.h));
    // No status marks.
    assert!(!c.fills().any(|(r, _)| inside(r, overlay_rect(rect))));
}

#[test]
fn subtitle_never_overlaps_the_age() {
    let long = "y".repeat(200);
    let s = status_state(LogoId::Claude, RowStatus::Done, &long);
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    let (age, _, _) = text_of(&c, rect, "now");
    for t in [long.as_str(), "Done"] {
        let Some(Op::Text { r, drawn, .. }) = row_texts(&c, rect, t).first().copied() else {
            panic!("{t}")
        };
        assert!(r.x + r.w <= age.x - ROW_TITLE_GAP + 1e-3, "{t}: {r:?}");
        assert!(*drawn <= r.w);
    }
}

#[test]
fn agent_titles_drop_leading_status_symbols() {
    assert_eq!(display_title("\u{2733} Claude Code", true), "Claude Code");
    assert_eq!(display_title("\u{2810}\u{2802}  Codex", true), "Codex");
    assert_eq!(display_title("\u{00B7} \u{25CF} build", true), "build");
    assert_eq!(display_title("\u{25D1}x", true), "x");
    // Only for agent rows.
    assert_eq!(
        display_title("\u{2733} Claude Code", false),
        "\u{2733} Claude Code"
    );
    // Letters, digits and symbols elsewhere stay.
    assert_eq!(display_title("Claude \u{2733}", true), "Claude \u{2733}");
    assert_eq!(display_title("42 tasks", true), "42 tasks");
    assert_eq!(display_title("\u{2776} first", true), "\u{2776} first");
    assert_eq!(display_title(" pwsh", true), " pwsh");
    // Never empty.
    assert_eq!(display_title("\u{2733} ", true), "\u{2733} ");
    assert_eq!(display_title("", true), "");
}

#[test]
fn agent_row_title_drops_the_symbol_but_terminal_row_keeps_it() {
    let s = status_state(
        LogoId::Claude,
        RowStatus::Working { phase: 0 },
        "\u{2733} Claude Code",
    );
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    assert_eq!(row_texts(&c, rect, "Claude Code").len(), 1);
    let s = status_state(LogoId::Terminal, RowStatus::None, "\u{2733} Claude Code");
    let (l, c) = draw(&s);
    let rect = row_rect(&l, &s, 0).expect("row");
    assert_eq!(row_texts(&c, rect, "\u{2733} Claude Code").len(), 1);
}

#[test]
fn the_footer_ring_tracks_usage_only_and_fits_in_the_footer() {
    use crate::views::usage::{UsageSource, fixture};
    let mut s = status_state(LogoId::Claude, RowStatus::Working { phase: 0 }, "trial");
    s.sidebar.agents = vec![LogoId::Claude];
    let (layout, mut canvas) = draw(&s);
    let top = layout.sidebar_parts.unwrap().footer_y;
    let rings = |c: &RecordingCanvas| {
        c.ops
            .iter()
            .filter_map(|op| match op {
                Op::StrokeRoundRect { r, c, .. } if *c == LIMIT_HIGH && r.y >= top => Some(*r),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(rings(&canvas), [] as [RectF; 0]);
    let mut data = fixture();
    data.limits[0].used_permille = 1000;
    let meters = quota::Meters::new(&data, UsageSource::Read("14:05".into()), |_, _| Some(50));
    quota::draw_meters(&mut canvas, &layout, &s.sidebar.agents, &meters, None, 1);
    let marks = rings(&canvas);
    assert_eq!(marks.len(), 1);
    assert!(
        near(marks[0].w, 11.0) && near(marks[0].h, 11.0) && marks[0].y + marks[0].h < top + 42.0
    );
    s.sidebar.rows[0].status = RowStatus::Done;
    let (_, mut idle) = draw(&s);
    quota::draw_meters(&mut idle, &layout, &s.sidebar.agents, &meters, None, 1);
    assert_eq!(rings(&idle), marks);
    let (_, mut expired) = draw(&s);
    quota::draw_meters(&mut expired, &layout, &s.sidebar.agents, &meters, None, 50);
    assert_eq!(rings(&expired), [] as [RectF; 0]);
}
