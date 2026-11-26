//! Agent usage drawing and layout, on the recording canvas.

use dolf_render::{Color, LogoId, RectF, TextStyle};

use super::{
    Provider, Range, UsageData, UsageHit, UsageLayout, UsageRecord, UsageSummary, UsageViewState,
    clamp_scroll, draw_usage, fixture, format_count, format_duration, format_tokens, summarize,
    view_summary,
};
use crate::chrome::recorder::{Op, RecordingCanvas};
use crate::chrome::theme::{
    AGENT_BAR, HEAT, INPUT_BAR, MINI_BAR, OUTPUT_BAR, PROVIDER_ANTHROPIC, PROVIDER_GOOGLE,
    PROVIDER_OPENAI, PROVIDER_OTHER, ROW_HOVER, TEXT, TEXT_SECONDARY, TOOLTIP_BG,
};

const WIDE: RectF = RectF {
    x: 281.0,
    y: 44.0,
    w: 1280.0,
    h: 1400.0,
};
const NARROW: RectF = RectF {
    x: 281.0,
    y: 44.0,
    w: 359.0,
    h: 700.0,
};

fn state(range: Range) -> UsageViewState {
    UsageViewState {
        range,
        agent: None,
        hover: None,
        pressed: None,
        scroll: 0.0,
        empty: false,
    }
}

fn record(pane: RectF, s: &UsageSummary, d: &UsageData, st: &UsageViewState) -> RecordingCanvas {
    let l = UsageLayout::compute(pane, s, st);
    let mut c = RecordingCanvas::new(1.0);
    draw_usage(&mut c, &l, s, d, st);
    c
}

fn rect_inside(r: RectF, pane: RectF) -> bool {
    [r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite())
        && r.w >= 0.0
        && r.h >= 0.0
        && r.x >= pane.x
        && r.y >= pane.y
        && r.x + r.w <= pane.x + pane.w + 0.001
        && r.y + r.h <= pane.y + pane.h + 0.001
}

fn point_inside(p: (f32, f32), pane: RectF) -> bool {
    rect_inside(
        RectF {
            x: p.0,
            y: p.1,
            w: 0.0,
            h: 0.0,
        },
        pane,
    )
}

/// Every op lies inside `pane`, with finite coordinates.
fn assert_all_inside(c: &RecordingCanvas, pane: RectF) {
    for op in &c.ops {
        let ok = match op {
            Op::FillRect { r, .. }
            | Op::FillRoundRect { r, .. }
            | Op::StrokeRoundRect { r, .. }
            | Op::Logo { r, .. } => rect_inside(*r, pane),
            Op::Text { r, drawn, .. } => rect_inside(*r, pane) && drawn.is_finite(),
            Op::Line {
                from, to, width, ..
            } => point_inside(*from, pane) && point_inside(*to, pane) && width.is_finite(),
        };
        assert!(ok, "{op:?} outside {pane:?}");
    }
}

fn centre(r: RectF) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn text_color(c: &RecordingCanvas, s: &str) -> Option<Color> {
    c.texts_of(s).find_map(|op| match op {
        Op::Text { c, .. } => Some(*c),
        _ => None,
    })
}

#[test]
fn kpi_labels_and_values_are_drawn() {
    let d = fixture();
    let st = state(Range::Days30);
    let s = view_summary(&d, &st);
    let c = record(WIDE, &s, &d, &st);
    for label in ["INPUT TOKENS", "OUTPUT TOKENS", "TASKS", "AGENT TIME"] {
        assert!(c.has_text(label), "{label}");
    }
    for value in [
        format_tokens(s.input.value),
        format_tokens(s.output.value),
        format_count(s.tasks.value),
        format_duration(s.agent_ms.value),
    ] {
        let style = c.texts_of(&value).find_map(|op| match op {
            Op::Text { style, .. } => Some(*style),
            _ => None,
        });
        assert_eq!(style, Some(TextStyle::Kpi), "{value}");
    }
    for title in [
        "Agent usage",
        "Last 30 days",
        "TOKENS BY DAY",
        "WHEN THEY WORK",
    ] {
        assert!(c.has_text(title), "{title}");
    }
    assert!(c.has_text("MODELS") && c.has_text("AGENTS"));
    assert!(c.has_text("click one to see only its usage"));
    assert_all_inside(&c, WIDE);
}

#[test]
fn empty_state_never_invents_numbers() {
    let allowed = [
        "7 days",
        "30 days",
        "90 days",
        "Last 7 days",
        "0",
        "6",
        "12",
        "18",
        "Usage appears here once agents run (Phase 5)",
    ];
    let mut st = state(Range::Days7);
    st.empty = true;
    // The honest empty summary, and a full one the empty state must ignore.
    for d in [UsageData::default(), fixture()] {
        let s = summarize(&d, Range::Days7, None);
        let l = UsageLayout::compute(WIDE, &s, &st);
        let mut c = RecordingCanvas::new(1.0);
        draw_usage(&mut c, &l, &s, &d, &st);
        let msg = c.texts_of("No agent data yet").next();
        assert!(
            matches!(
                msg,
                Some(Op::Text {
                    style: TextStyle::BodyMed,
                    ..
                })
            ),
            "{msg:?}"
        );
        assert!(c.has_text("Usage appears here once agents run (Phase 5)"));
        assert!(c.has_text("\u{2014}"));
        for op in &c.ops {
            if let Op::Text { s, .. } = op {
                let digits = s.chars().any(|ch| ch.is_ascii_digit());
                assert!(!digits || allowed.contains(&s.as_str()), "invented {s:?}");
            }
        }
        let bars = [
            MINI_BAR,
            INPUT_BAR,
            OUTPUT_BAR,
            AGENT_BAR,
            PROVIDER_ANTHROPIC,
            PROVIDER_OPENAI,
            PROVIDER_GOOGLE,
            PROVIDER_OTHER,
        ];
        assert!(
            c.fills().all(|(_, col)| !bars.contains(&col)),
            "bars in the empty state"
        );
        assert!(c.ops.iter().all(|op| !matches!(op, Op::Logo { .. })));
        assert!(l.model_rows.is_empty() && l.agent_rows.is_empty());
        assert_all_inside(&c, WIDE);
    }
}

#[test]
fn heatmap_has_168_cells() {
    let d = fixture();
    let st = state(Range::Days90);
    let s = view_summary(&d, &st);
    let c = record(WIDE, &s, &d, &st);
    let cells: Vec<Color> = c
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::FillRoundRect { r, radius, c }
                if (*radius - 2.0).abs() < f32::EPSILON
                    && HEAT.contains(c)
                    && (r.h - 16.0).abs() < f32::EPSILON =>
            {
                Some(*c)
            }
            _ => None,
        })
        .collect();
    assert_eq!(cells.len(), 168);
    let shades = HEAT.iter().filter(|h| cells.contains(h)).count();
    assert!(shades >= 4, "{shades} shades");
    assert!(cells.contains(&HEAT[0]) && cells.contains(&HEAT[5]));
    for letter in ["M", "T", "W", "F", "S", "less", "more"] {
        assert!(c.has_text(letter), "{letter}");
    }
    let (weekday, hour) = s.busiest.unwrap();
    let day = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][usize::from(weekday)];
    assert!(c.has_text(&format!("most active {day} {hour} h")));
}

#[test]
fn selected_agent_is_highlighted_and_others_dimmed() {
    let d = fixture();
    let mut st = state(Range::Days30);
    st.agent = Some(1);
    let s = view_summary(&d, &st);
    // Every agent stays listed (and clickable) while one is selected.
    assert_eq!(s.agents.len(), d.agents.len());
    let l = UsageLayout::compute(WIDE, &s, &st);
    let mut c = RecordingCanvas::new(1.0);
    draw_usage(&mut c, &l, &s, &d, &st);
    let row = l
        .agent_rows
        .iter()
        .find(|(a, _)| *a == 1)
        .map(|(_, r)| *r)
        .unwrap();
    assert!(c.fills().any(|(r, col)| r == row && col == ROW_HOVER));
    assert_eq!(text_color(&c, &d.agents[1].0), Some(TEXT));
    for (i, (name, _)) in d.agents.iter().enumerate() {
        if i != 1 {
            assert_eq!(text_color(&c, name), Some(TEXT_SECONDARY), "{name}");
        }
    }
    assert_eq!(l.hit(centre(row)), Some(UsageHit::Agent(1)));
    // The KPIs are those of the selected agent alone.
    assert_eq!(s.input, summarize(&d, Range::Days30, Some(1)).input);
}

#[test]
fn model_tooltip_is_drawn_last() {
    let d = fixture();
    let mut st = state(Range::Days30);
    st.hover = Some(UsageHit::Model(0));
    let s = view_summary(&d, &st);
    let c = record(WIDE, &s, &d, &st);
    assert!(matches!(c.ops.last(), Some(Op::Text { .. })));
    assert!(c.fills().any(|(_, col)| col == TOOLTIP_BG));
    assert!(c.ops.iter().any(
        |op| matches!(op, Op::Text { s, style: TextStyle::BodySemi, .. } if s.starts_with("model-a"))
    ));
    assert_all_inside(&c, WIDE);
}

#[test]
fn tooltip_is_clamped_inside_the_pane() {
    let d = fixture();
    let st0 = state(Range::All);
    let s = view_summary(&d, &st0);
    for pane in [
        NARROW,
        WIDE,
        RectF {
            x: 0.0,
            y: 0.0,
            w: 800.0,
            h: 500.0,
        },
    ] {
        let l0 = UsageLayout::compute(pane, &s, &st0);
        let max = clamp_scroll(f32::MAX, l0.content_h, pane.h);
        for scroll in [0.0, max / 2.0, max] {
            for m in 0..d.models.len() {
                let mut st = st0.clone();
                st.scroll = scroll;
                st.hover = Some(UsageHit::Model(m));
                let c = record(pane, &s, &d, &st);
                assert_all_inside(&c, pane);
            }
        }
    }
}

#[test]
fn narrow_usage_layout_stacks_and_stays_inside() {
    let d = fixture();
    let st0 = state(Range::Days7);
    let s = view_summary(&d, &st0);
    let l = UsageLayout::compute(NARROW, &s, &st0);
    // KPIs in 2 x 2.
    assert!((l.kpis[0].y - l.kpis[1].y).abs() < f32::EPSILON);
    assert!(l.kpis[2].y >= l.kpis[0].y + 140.0);
    assert!((l.kpis[0].x - l.kpis[2].x).abs() < f32::EPSILON);
    assert!((l.kpis[0].h - 140.0).abs() < f32::EPSILON);
    // Rows stacked.
    assert!(l.heat.head.y >= l.tokens.body.y + l.tokens.body.h);
    assert!(l.agents.head.y >= l.models.body.y + l.models.body.h);
    // 32 DIP side margins.
    assert!((l.kpis[0].x - (NARROW.x + 32.0)).abs() < f32::EPSILON);
    assert!(l.content_h > NARROW.h);

    let max = clamp_scroll(1e9, l.content_h, NARROW.h);
    assert!(max > 0.0);
    for scroll in [0.0, max / 3.0, max] {
        for hover in [None, Some(UsageHit::Model(0)), Some(UsageHit::Agent(0))] {
            let mut st = st0.clone();
            st.scroll = scroll;
            st.hover = hover;
            let c = record(NARROW, &s, &d, &st);
            assert!(c.ops.len() > 10);
            assert_all_inside(&c, NARROW);
        }
    }
    // Wide: four KPIs in a row and the rows side by side.
    let w = UsageLayout::compute(WIDE, &s, &st0);
    assert!((w.kpis[0].y - w.kpis[3].y).abs() < f32::EPSILON);
    assert!((w.tokens.head.y - w.heat.head.y).abs() < f32::EPSILON);
    assert!((w.models.head.y - w.agents.head.y).abs() < f32::EPSILON);
}

#[test]
fn scroll_is_clamped() {
    assert!(clamp_scroll(-5.0, 2000.0, 700.0).abs() < f32::EPSILON);
    assert!((clamp_scroll(1e9, 2000.0, 700.0) - 1300.0).abs() < f32::EPSILON);
    assert!((clamp_scroll(200.0, 2000.0, 700.0) - 200.0).abs() < f32::EPSILON);
    assert!(clamp_scroll(50.0, 500.0, 700.0).abs() < f32::EPSILON);
    assert!(clamp_scroll(f32::NAN, 2000.0, 700.0).abs() < f32::EPSILON);
    assert!(clamp_scroll(10.0, f32::NAN, 700.0).abs() < f32::EPSILON);
}

#[test]
fn range_segment_hits() {
    let d = fixture();
    let st = state(Range::Days7);
    let s = view_summary(&d, &st);
    for pane in [WIDE, NARROW] {
        let l = UsageLayout::compute(pane, &s, &st);
        let ranges: Vec<Range> = l.segments.iter().map(|(r, _)| *r).collect();
        assert_eq!(
            ranges,
            [Range::Days7, Range::Days30, Range::Days90, Range::All]
        );
        for (range, r) in l.segments {
            assert!(r.w > 0.0);
            assert_eq!(l.hit(centre(r)), Some(UsageHit::Range(range)));
        }
        assert_eq!(l.hit(centre(l.esc)), Some(UsageHit::Esc));
        assert_eq!(l.hit((pane.x + 1.0, pane.y + 1.0)), None);
    }
}

#[test]
fn model_rows_are_capped_with_a_more_row() {
    let mut d = fixture();
    let n = d.models.len();
    for i in 0..4 {
        d.models.push((format!("extra-{i}"), Provider::Other));
        d.records.push(UsageRecord {
            days_ago: 0,
            weekday: 0,
            hour: 1,
            agent: 0,
            model: n + i,
            input: 10,
            cached_input: 0,
            output: 1,
            turns: 1,
            tasks: 1,
            ms: 1,
        });
    }
    let st = state(Range::Days7);
    let s = view_summary(&d, &st);
    let lay = UsageLayout::compute(WIDE, &s, &st);
    assert_eq!(lay.model_rows.len(), 6);
    let c = record(WIDE, &s, &d, &st);
    let more = s.models.len() - 6;
    assert!(c.has_text(&format!("{more} more")));
}

#[test]
fn provider_bar_fills_its_width() {
    let d = fixture();
    let st = state(Range::Days30);
    let s = view_summary(&d, &st);
    let c = record(WIDE, &s, &d, &st);
    let providers = [
        PROVIDER_ANTHROPIC,
        PROVIDER_OPENAI,
        PROVIDER_GOOGLE,
        PROVIDER_OTHER,
    ];
    let segs: Vec<RectF> = c
        .fills()
        .filter(|(r, col)| providers.contains(col) && (r.h - 4.0).abs() < f32::EPSILON)
        .map(|(r, _)| r)
        .collect();
    assert!(segs.len() >= 3, "{segs:?}");
    let l = UsageLayout::compute(WIDE, &s, &st);
    let first = segs.first().unwrap();
    let last = segs.last().unwrap();
    assert!((first.x - l.models.body.x).abs() < 0.01);
    assert!(
        (last.x + last.w - (l.models.body.x + l.models.body.w)).abs() < 0.01,
        "{last:?} vs {:?}",
        l.models.body
    );
}

#[test]
fn degenerate_panes_and_huge_values_are_safe() {
    let huge = UsageData {
        agents: vec![
            ("a".repeat(300), LogoId::Claude),
            ("b".into(), LogoId::Grok),
        ],
        models: vec![
            ("m".repeat(300), Provider::Anthropic),
            ("n".into(), Provider::Google),
        ],
        records: (0..4)
            .map(|i| UsageRecord {
                days_ago: i,
                weekday: u8::try_from(i).unwrap(),
                hour: 23,
                agent: usize::from(i % 2),
                model: usize::from(i % 2),
                input: u64::MAX,
                cached_input: u64::MAX,
                output: u64::MAX,
                turns: u32::MAX,
                tasks: u32::MAX,
                ms: u64::MAX,
            })
            .collect(),
    };
    let panes = [
        RectF {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        },
        RectF {
            x: 10.0,
            y: 10.0,
            w: 1.0,
            h: 1.0,
        },
        RectF {
            x: 0.0,
            y: 44.0,
            w: 40.0,
            h: 900.0,
        },
        RectF {
            x: 0.0,
            y: 44.0,
            w: 1500.0,
            h: 30.0,
        },
        NARROW,
        WIDE,
    ];
    for d in [huge, UsageData::default(), fixture()] {
        for range in [Range::Days7, Range::Days30, Range::Days90, Range::All] {
            for empty in [false, true] {
                for pane in panes {
                    let mut st = state(range);
                    st.empty = empty;
                    st.agent = Some(0);
                    let s = view_summary(&d, &st);
                    let l = UsageLayout::compute(pane, &s, &st);
                    assert!(l.content_h.is_finite() && l.content_h >= 0.0);
                    for scroll in [0.0, f32::MAX, -1.0, f32::NAN] {
                        st.scroll = clamp_scroll(scroll, l.content_h, pane.h);
                        st.hover = Some(UsageHit::Model(0));
                        let c = record(pane, &s, &d, &st);
                        assert_all_inside(&c, pane);
                        // Long names are cut by `Canvas::text` within their rectangle.
                        for op in &c.ops {
                            if let Op::Text { r, drawn, .. } = op {
                                assert!(*drawn <= r.w.max(0.0) + 0.001);
                            }
                        }
                    }
                }
            }
        }
    }
}
