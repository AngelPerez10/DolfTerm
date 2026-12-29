use dolf_render::RectF;

use super::*;
use crate::chrome::ChromeLayout;
use crate::chrome::recorder::{Op, RecordingCanvas};
use crate::chrome::theme::{DONE_GREEN, INPUT_BAR, LIMIT_HIGH, METER_BG, OUTPUT_BAR};
use crate::views::usage::fixture;

fn demo(data: &UsageData) -> Meters {
    Meters::new(data, UsageSource::Read("14:05".into()), |_, m| {
        Some(if m == 300 { 5 } else { 7 })
    })
}

#[test]
fn ring_shows_the_most_used_unexpired_plan_window() {
    let mut data = fixture();
    let mut other = data.limits[1].clone();
    other.window = "weekly · model-a".into();
    other.used_permille = 1000;
    data.limits.push(other);
    let m = demo(&data);
    assert_eq!(m.primary(LogoId::Claude, 1).unwrap().used_permille, 640);
    assert_eq!(m.primary(LogoId::OpenAi, 1).unwrap().used_permille, 920);
    assert_eq!(m.primary(LogoId::Claude, 5).unwrap().used_permille, 315);
    assert_eq!(m.primary(LogoId::Claude, 7), None);
    assert_eq!(m.primary(LogoId::OpenAi, 9), None);
    assert_eq!(m.primary(LogoId::Gemini, 1), None);
    data.limits[1].used_permille = 640;
    assert_eq!(
        demo(&data).primary(LogoId::Claude, 1).unwrap().window,
        "5 hours"
    );
    data.limits[1].used_permille = 1225;
    assert_eq!(
        percentage(
            demo(&data)
                .primary(LogoId::Claude, 1)
                .unwrap()
                .used_permille
        ),
        "122.5%"
    );
}

/// The same rule for the ring, the card and the strip.
#[test]
fn what_is_spent_turns_orange_at_90_percent() {
    let mut data = fixture();
    data.limits.truncate(1);
    data.limits[0].agent = 0;
    for (permille, color) in [(899, DONE_GREEN), (900, LIMIT_HIGH), (1000, LIMIT_HIGH)] {
        data.limits[0].used_permille = permille;
        let m = demo(&data);
        let l = ChromeLayout::compute((900.0, 640.0), 1, true);
        let mut c = RecordingCanvas::new(1.0);
        draw_meters(&mut c, &l, &LOGOS[..1], &m, Some(LogoId::Claude), 0);
        let strip = RectF {
            x: 0.0,
            y: 0.0,
            w: 700.0,
            h: 34.0,
        };
        let mut pane = RecordingCanvas::new(1.0);
        PaneUsage::Agent(LogoId::Claude).draw(&mut pane, strip, &m, 0);
        let other = if color == LIMIT_HIGH {
            DONE_GREEN
        } else {
            LIMIT_HIGH
        };
        let uses = |c: &RecordingCanvas, want| {
            c.ops.iter().any(|op| match op {
                Op::Line { c, .. }
                | Op::FillRoundRect { c, .. }
                | Op::StrokeRoundRect { c, .. }
                | Op::Text { c, .. } => *c == want,
                _ => false,
            })
        };
        for (place, drawn) in [("card and ring", &c), ("strip", &pane)] {
            assert!(uses(drawn, color), "{place} at {permille}");
            assert!(!uses(drawn, other), "{place} at {permille}");
        }
    }
}

#[test]
fn chart_filters_invalid_records_and_keeps_a_full_week() {
    let mut data = fixture();
    let mut r = data.records[0].clone();
    r.input = 34;
    r.output = 18;
    r.agent = 0;
    r.days_ago = 6;
    data.records = vec![r.clone()];
    r.days_ago = 7;
    data.records.push(r.clone());
    r.days_ago = 0;
    r.hour = 25;
    data.records.push(r.clone());
    r.hour = 3;
    r.input = u64::MAX;
    data.records.extend([r.clone(), r]);
    let meters = demo(&data);
    let m = meters.get(LogoId::Claude).unwrap();
    assert_eq!(
        m.days[0],
        Tokens {
            input: 34,
            output: 18
        }
    );
    assert_eq!(m.days[1..6], [Tokens::default(); 5]);
    assert_eq!(
        m.days[6],
        Tokens {
            input: u64::MAX,
            output: 36
        }
    );
    assert_eq!(m.total.total(), u64::MAX);
    assert_eq!(meters.get(LogoId::OpenAi).unwrap().total, Tokens::default());
}

const LOGOS: [LogoId; 2] = [LogoId::Claude, LogoId::OpenAi];

#[test]
fn the_card_appears_only_on_the_matching_logo_and_stays_above_it() {
    const DAY: i64 = 24 * 3600;
    let week = Pace {
        starts_at: -6 * DAY,
        resets_at: DAY,
        midnight: -5 * DAY,
        weekday: 0,
        points: vec![(-3 * DAY, 300), (-DAY / 2, 920)],
    };
    let m = demo(&fixture()).with_pace(LogoId::OpenAi, week);
    for scale in [1.0, 1.25, 1.5] {
        for client in [(640.0, 320.0), (800.0, 540.0), (1536.0, 860.0)] {
            let l = ChromeLayout::compute(client, 1, true);
            let parts = l.sidebar_parts.unwrap();
            let mut c = RecordingCanvas::new(scale);
            let p = center(&parts, 1);
            assert_eq!(meter_at(&l, &LOGOS, p), Some(LogoId::OpenAi));
            assert_eq!(meter_at(&l, &LOGOS, (p.0, p.1 + 22.0)), None);
            let first = center(&parts, 0).0;
            for x in 0..=33_u8 {
                let at = (first + f32::from(x), p.1);
                assert!(meter_at(&l, &LOGOS, at).is_some(), "a gap at {x}");
            }
            assert_eq!(meter_at(&l, &LOGOS, center(&parts, 2)), None);
            draw_meters(&mut c, &l, &LOGOS, &m, None, 0);
            assert!(!c.ops.iter().any(|op| matches!(op, Op::Text { .. })));
            assert!(
                c.ops
                    .iter()
                    .any(|op| matches!(op, Op::Line { c: DONE_GREEN, .. }))
            );
            draw_meters(&mut c, &l, &LOGOS, &m, Some(LogoId::OpenAi), 0);
            let panel = c
                .ops
                .iter()
                .find_map(|op| match op {
                    Op::FillRoundRect {
                        c: METER_BG,
                        r,
                        radius: 12.0,
                        ..
                    } => Some(*r),
                    _ => None,
                })
                .expect("floating panel");
            assert!(panel.y >= 0.0 && panel.y + panel.h < parts.footer_y);
            assert!(panel.x >= 0.0 && panel.x + panel.w <= client.0);
            for label in [
                "Codex CLI",
                "8%",
                "available this week",
                "92% used",
                "Resets Sun 4 Jan 14:05",
                "5 hours",
                "62% available",
                "Resets 18:20",
            ] {
                assert!(
                    c.ops
                        .iter()
                        .any(|op| matches!(op,Op::Text{s,..} if s==label))
                );
            }
            let says = |c: &RecordingCanvas, text: &str| {
                let mut texts = c.ops.iter();
                texts.any(|op| matches!(op, Op::Text { s, .. } if s == text))
            };
            // The week only where there is room for it.
            let ends = "At this pace, it runs out 1 day early";
            assert_eq!(says(&c, ends), client.1 > 400.0);
            for op in &c.ops {
                if let Op::Text { r, drawn, s, .. } = op {
                    assert!(
                        r.x >= panel.x
                            && r.y >= panel.y
                            && r.x + r.w <= panel.x + panel.w + 0.01
                            && r.y + r.h <= panel.y + panel.h,
                        "{s}"
                    );
                    assert!(*drawn > 0.0, "{s}");
                }
            }
        }
    }
}

#[test]
fn no_fabricated_quota_when_reading_is_off_or_unavailable() {
    let l = ChromeLayout::compute((900.0, 640.0), 1, true);
    for source in [
        UsageSource::Off,
        UsageSource::Failed,
        UsageSource::Reading,
        UsageSource::Read("14:05".into()),
    ] {
        let m = Meters::new(&UsageData::default(), source, |_, _| None);
        let mut c = RecordingCanvas::new(1.0);
        draw_meters(&mut c, &l, &LOGOS, &m, Some(LogoId::Claude), 0);
        assert!(
            !c.ops
                .iter()
                .any(|op| matches!(op,Op::Text{s,..} if s.contains('%')))
        );
        assert!(
            !c.ops
                .iter()
                .any(|op| matches!(op, Op::Line { c: DONE_GREEN, .. }))
        );
    }
    let l = ChromeLayout::compute((900.0, 640.0), 1, false);
    let mut c = RecordingCanvas::new(1.0);
    draw_meters(
        &mut c,
        &l,
        &LOGOS,
        &demo(&fixture()),
        Some(LogoId::Claude),
        0,
    );
    assert_eq!(c.ops, [] as [Op; 0]);
    assert_eq!(meter_at(&l, &LOGOS, (30.0, 575.0)), None);
}

#[test]
fn both_plan_meters_are_present_before_an_agent_has_started() {
    let meters = Meters::new(
        &UsageData::default(),
        UsageSource::Read("14:05".into()),
        |_, _| None,
    );
    let logos = meters.footer_logos(&[]);
    assert_eq!(logos, LOGOS);
    assert_eq!(
        meters.footer_logos(&[LogoId::OpenAi, LogoId::Gemini]),
        [LogoId::Claude, LogoId::OpenAi, LogoId::Gemini]
    );
    let l = ChromeLayout::compute((640.0, 400.0), 1, true);
    let mut c = RecordingCanvas::new(1.0);
    draw_meters(&mut c, &l, &logos, &meters, Some(LogoId::Claude), 0);
    for text in ["5 hours", "Weekly", "—"] {
        assert!(
            c.ops
                .iter()
                .any(|op| matches!(op,Op::Text{s,..} if s==text))
        );
    }
    let off = Meters::new(&UsageData::default(), UsageSource::Off, |_, _| None);
    assert_eq!(off.footer_logos(&[LogoId::OpenAi]), [LogoId::OpenAi]);
}

#[test]
fn a_plain_shell_shows_both_plans_but_a_split_only_shows_its_agent() {
    use dolf_render::{Canvas, RectF};
    let meters = demo(&fixture());
    for width in [224.0, 320.0, 375.0, 376.0, 420.0, 600.0, 840.0, 1320.0] {
        let area = RectF {
            x: 20.0,
            y: 650.0,
            w: width,
            h: 34.0,
        };
        let mut c = RecordingCanvas::new(1.0);
        PaneUsage::Plan.draw(&mut c, area, &meters, 1);
        let mut texts = Vec::new();
        for op in &c.ops {
            if let Op::Text {
                r, s, style, drawn, ..
            } = op
            {
                assert!(r.x >= area.x && r.x + r.w <= area.x + width + 0.01);
                assert!(r.y >= area.y && r.y + r.h <= area.y + area.h);
                assert!(
                    r.w >= *drawn && *drawn >= RecordingCanvas::new(1.0).measure(s, *style),
                    "{width} {s} {r:?}"
                );
                texts.push(s.as_str());
            }
        }
        let row = texts.join(" ");
        for text in ["36%", "8%"] {
            assert!(row.contains(text), "{row}");
        }
        if width >= 600.0 {
            for text in ["Claude Code", "Codex CLI", "5 hours", "weekly"] {
                assert!(row.contains(text), "{row}");
            }
        }
        let mut c = RecordingCanvas::new(1.0);
        PaneUsage::Agent(LogoId::Claude).draw(&mut c, area, &meters, 1);
        assert!(
            c.ops
                .iter()
                .any(|op| matches!(op,Op::Text{s,..} if s=="36% left"))
        );
        assert!(
            !c.ops
                .iter()
                .any(|op| matches!(op,Op::Text{s,..} if s.contains("8%")))
        );
    }
}

#[test]
fn expired_limits_leave_real_tokens_but_never_imply_a_quota() {
    use dolf_render::RectF;
    let meters = demo(&fixture());
    let area = RectF {
        x: 20.0,
        y: 650.0,
        w: 500.0,
        h: 34.0,
    };
    let mut c = RecordingCanvas::new(1.0);
    assert!(!meters.has_plan(7));
    PaneUsage::Plan.draw(&mut c, area, &meters, 7);
    assert_eq!(c.ops, [] as [Op; 0]);
    PaneUsage::Agent(LogoId::Claude).draw(&mut c, area, &meters, 7);
    assert!(
        c.ops
            .iter()
            .any(|op| matches!(op,Op::Text{s,..} if s.starts_with("7 days")))
    );
    assert!(
        !c.ops
            .iter()
            .any(|op| matches!(op,Op::Text{s,..} if s.contains('%')))
    );
}

/// Without a weekly plan there is no week to draw: the tokens take its place.
#[test]
fn the_tokens_show_when_there_is_no_weekly_plan() {
    let mut data = fixture();
    data.limits.retain(|l| l.window != "weekly");
    for (limits, says) in [
        (data.limits.clone(), "available for 5 hours"),
        (vec![], "Weekly"),
    ] {
        data.limits = limits;
        let l = ChromeLayout::compute((900.0, 640.0), 1, true);
        let mut c = RecordingCanvas::new(1.0);
        draw_meters(&mut c, &l, &LOGOS, &demo(&data), Some(LogoId::Claude), 0);
        for text in [says, "Tokens · Last 7 days"] {
            let mut ops = c.ops.iter();
            assert!(
                ops.any(|op| matches!(op, Op::Text { s, .. } if s == text)),
                "{text}"
            );
        }
        for color in [INPUT_BAR, OUTPUT_BAR] {
            let mut ops = c.ops.iter();
            assert!(ops.any(|op| matches!(op, Op::FillRoundRect { c, .. } if *c == color)));
        }
    }
}
