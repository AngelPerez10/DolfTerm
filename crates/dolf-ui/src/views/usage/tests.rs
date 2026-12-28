//! Agent usage drawing and layout, on the recording canvas.

use dolf_render::{Canvas, Color, LogoId, RectF, TextStyle};

use super::draw::draw_all;
use super::layout::visible;
use super::{
    Cost, Provider, Range, UsageData, UsageHit, UsageLayout, UsageLimit, UsageLine, UsageRecord,
    UsageSource, UsageSummary, UsageViewState, clamp_scroll, draw_usage, fixture, format_cost,
    format_count, format_duration, format_tokens, summarize, view_summary,
};
use crate::chrome::recorder::{Op, RecordingCanvas};
use crate::chrome::theme::{
    AGENT_BAR, DELTA_BG, HEAT, INPUT_BAR, LIMIT_HIGH, MINI_BAR, OUTPUT_BAR, PROVIDER_ANTHROPIC,
    PROVIDER_GOOGLE, PROVIDER_OPENAI, PROVIDER_OTHER, ROW_HOVER, SURFACE_2, TEXT, TEXT_SECONDARY,
    TOOLTIP_BG,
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
        source: UsageSource::Read("14:05".to_owned()),
    }
}

fn record(pane: RectF, s: &UsageSummary, d: &UsageData, st: &UsageViewState) -> RecordingCanvas {
    draw_checked(&UsageLayout::compute(pane, s, st), s, d, st)
}

/// Draws and requires that nothing was dropped as misplaced: only what crosses the top or
/// bottom edge (scroll) may be left out.
fn draw_checked(
    l: &UsageLayout,
    s: &UsageSummary,
    d: &UsageData,
    st: &UsageViewState,
) -> RecordingCanvas {
    let mut c = RecordingCanvas::new(1.0);
    let misplaced = draw_all(&mut c, l, s, d, st);
    assert_eq!(misplaced, 0, "misplaced in {:?}", l.pane);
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
    for label in [
        "INPUT TOKENS",
        "OUTPUT TOKENS",
        "EST. COST",
        "TASKS",
        "AGENT TIME",
    ] {
        assert!(c.has_text(label), "{label}");
    }
    for value in [
        format_tokens(s.input.value),
        format_tokens(s.output.value),
        format_cost(Cost {
            nano: s.cost.value,
            unpriced: s.unpriced,
        }),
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
        "Last 30 days \u{b7} updated 14:05",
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
        "Last 7 days \u{b7} updated 14:05",
        "0",
        "6",
        "12",
        "18",
    ];
    let mut st = state(Range::Days7);
    st.empty = true;
    // The honest empty summary, and a full one the empty state must ignore.
    for d in [UsageData::default(), fixture()] {
        let s = summarize(&d, Range::Days7, None);
        let l = UsageLayout::compute(WIDE, &s, &st);
        let c = draw_checked(&l, &s, &d, &st);
        let mut public = RecordingCanvas::new(1.0);
        draw_usage(&mut public, &l, &s, &d, &st);
        assert_eq!(public.ops, c.ops);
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
        assert!(c.has_text("Usage appears here once Claude Code or Codex CLI has worked"));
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
            LIMIT_HIGH,
        ];
        assert!(
            c.fills().all(|(_, col)| !bars.contains(&col)),
            "bars in the empty state"
        );
        assert!(c.ops.iter().all(|op| !matches!(op, Op::Logo { .. })));
        assert!(l.model_rows.is_empty() && l.agent_rows.is_empty() && l.limit_rows.is_empty());
        assert!(!c.has_text("click one to see only its usage"));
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
    let c = draw_checked(&l, &s, &d, &st);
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
    let mut shown = 0;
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
            for model in 0..d.models.len() {
                let mut st = st0.clone();
                st.scroll = scroll;
                st.hover = Some(UsageHit::Model(model));
                let lay = UsageLayout::compute(pane, &s, &st);
                let c = draw_checked(&lay, &s, &d, &st);
                assert_all_inside(&c, pane);
                // The tooltip is there whenever its row is.
                let row_shown = lay
                    .model_rows
                    .iter()
                    .any(|(idx, row)| *idx == model && visible(pane, *row));
                let tip = c.fills().find(|(_, col)| *col == TOOLTIP_BG);
                if row_shown {
                    shown += 1;
                    let (tip_r, _) =
                        tip.unwrap_or_else(|| panic!("no tooltip for {model} in {pane:?}"));
                    assert!(rect_inside(tip_r, pane));
                } else {
                    assert!(tip.is_none());
                }
            }
        }
    }
    assert!(shown > 10, "{shown} tooltips");
}

#[test]
fn narrow_usage_layout_stacks_and_stays_inside() {
    let d = fixture();
    let st0 = state(Range::Days7);
    let s = view_summary(&d, &st0);
    let l = UsageLayout::compute(NARROW, &s, &st0);
    // KPIs in rows of two, two and one, the last one as wide as the row.
    assert!((l.kpis[0].y - l.kpis[1].y).abs() < f32::EPSILON);
    assert!(l.kpis[2].y >= l.kpis[0].y + 140.0);
    assert!((l.kpis[0].x - l.kpis[2].x).abs() < f32::EPSILON);
    assert!((l.kpis[0].h - 140.0).abs() < f32::EPSILON);
    assert!(l.kpis[4].y > l.kpis[3].y && (l.kpis[4].w - l.tokens.head.w).abs() < 0.01);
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
    // In between: rows of three and two that fill the width.
    let mid = UsageLayout::compute(RectF { w: 700.0, ..WIDE }, &s, &st0);
    assert!((mid.kpis[0].y - mid.kpis[2].y).abs() < f32::EPSILON);
    assert!(mid.kpis[3].y > mid.kpis[2].y);
    for last in [mid.kpis[2], mid.kpis[4]] {
        assert!((last.x + last.w - (WIDE.x + 700.0 - 32.0)).abs() < 0.01);
    }
    // Wide: every KPI in a row and the rows side by side.
    let w = UsageLayout::compute(WIDE, &s, &st0);
    assert!((w.kpis[0].y - w.kpis[4].y).abs() < f32::EPSILON);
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
            cost_nano: 1,
            unpriced: 0,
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
                cost_nano: u64::MAX,
                unpriced: u32::MAX,
            })
            .collect(),
        limits: (0..3)
            .map(|agent| UsageLimit {
                agent,
                window: "w".repeat(300),
                used_permille: u32::MAX / 2,
                resets: "r".repeat(300),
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

#[test]
fn selected_agent_without_usage_keeps_its_row() {
    let mut d = fixture();
    d.agents.push(("idle".to_owned(), LogoId::Junie));
    let idle = d.agents.len() - 1;
    let mut st = state(Range::Days7);
    st.agent = Some(idle);
    let s = view_summary(&d, &st);
    let zeros = UsageLine {
        id: idle,
        ..UsageLine::default()
    };
    assert_eq!(s.agents.last(), Some(&zeros));
    let l = UsageLayout::compute(WIDE, &s, &st);
    let row = l.agent_rows.iter().find(|(a, _)| *a == idle).unwrap().1;
    let c = draw_checked(&l, &s, &d, &st);
    assert!(c.fills().any(|(r, col)| r == row && col == ROW_HOVER));
    assert_eq!(text_color(&c, "idle"), Some(TEXT));
    // An index outside the data gets no row.
    st.agent = Some(99);
    assert_eq!(view_summary(&d, &st).agents.len(), d.agents.len() - 1);
}

#[test]
fn equal_heat_cells_get_the_top_shade() {
    let d = UsageData {
        agents: vec![("a".to_owned(), LogoId::Claude)],
        models: vec![("m".to_owned(), Provider::Anthropic)],
        records: [(1_u8, 10_u8), (3, 15)]
            .iter()
            .map(|&(weekday, hour)| UsageRecord {
                days_ago: 0,
                weekday,
                hour,
                agent: 0,
                model: 0,
                input: 100,
                cached_input: 0,
                output: 10,
                turns: 1,
                tasks: 1,
                ms: 1,
                cost_nano: 1,
                unpriced: 0,
            })
            .collect(),
        limits: Vec::new(),
    };
    let st = state(Range::Days7);
    let s = view_summary(&d, &st);
    let c = record(WIDE, &s, &d, &st);
    let top = c
        .ops
        .iter()
        .filter(|op| {
            matches!(op, Op::FillRoundRect { r, c, .. }
                if *c == HEAT[5] && (r.h - 16.0).abs() < f32::EPSILON)
        })
        .count();
    assert_eq!(top, 2);
}

#[test]
fn delta_pill_is_green_only_when_up() {
    let d = fixture();
    let st = state(Range::Days30);
    let mut s = view_summary(&d, &st);
    s.input.delta_pct = Some(0);
    s.output.delta_pct = Some(5);
    s.tasks.delta_pct = Some(-3);
    s.agent_ms.delta_pct = None;
    s.cost.delta_pct = Some(7);
    let c = record(WIDE, &s, &d, &st);
    let pill = |txt: &str| {
        let r = c
            .texts_of(txt)
            .find_map(|op| match op {
                Op::Text { r, .. } => Some(*r),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{txt}"));
        c.fills().find(|(f, _)| *f == r).map(|(_, col)| col)
    };
    assert_eq!(pill("+0%"), Some(SURFACE_2));
    assert_eq!(pill("+5%"), Some(DELTA_BG));
    assert_eq!(pill("\u{2212}3%"), Some(SURFACE_2));
    // Spending more is not good news.
    assert_eq!(pill("+7%"), Some(SURFACE_2));
}

#[test]
fn narrow_kpi_labels_are_whole_next_to_their_pill() {
    let d = fixture();
    let st = state(Range::Days7);
    let s = view_summary(&d, &st);
    assert!(s.input.delta_pct.is_some() && s.output.delta_pct.is_some());
    let l = UsageLayout::compute(NARROW, &s, &st);
    let mut c = draw_checked(&l, &s, &d, &st);
    let labels = [
        "INPUT TOKENS",
        "OUTPUT TOKENS",
        "EST. COST",
        "TASKS",
        "AGENT TIME",
    ];
    let kpis = [s.input, s.output, s.cost, s.tasks, s.agent_ms];
    for ((label, kpi), card) in labels.iter().zip(kpis).zip(l.kpis) {
        let full = c.measure(label, TextStyle::Label);
        let (lr, drawn) = c
            .texts_of(label)
            .find_map(|op| match op {
                Op::Text { r, drawn, .. } => Some((*r, *drawn)),
                _ => None,
            })
            .unwrap();
        assert!(
            (drawn - full).abs() < 0.01,
            "{label} cut: {drawn} of {full}"
        );
        let txt = super::format_delta(kpi.delta_pct.unwrap());
        let pr = c
            .ops
            .iter()
            .find_map(|op| match op {
                Op::Text { r, s, .. } if *s == txt && rect_inside(*r, card) => Some(*r),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no pill for {label}"));
        let apart = pr.x >= lr.x + lr.w || pr.y >= lr.y + lr.h;
        assert!(apart, "{label}: pill {pr:?} over label {lr:?}");
    }
}

#[test]
fn plan_limits_show_what_is_spent_and_when_it_resets() {
    let d = fixture();
    let st = state(Range::Days7);
    let s = view_summary(&d, &st);
    let c = record(WIDE, &s, &d, &st);
    assert!(c.has_text("PLAN LIMITS"));
    let agent = &d.agents[1].0;
    for text in [
        format!("{agent} \u{b7} 5 hours"),
        format!("{agent} \u{b7} weekly"),
        "38% used".to_owned(),
        "92% used".to_owned(),
        "resets 18:20".to_owned(),
        "resets Sun 4 Jan 14:05".to_owned(),
    ] {
        assert!(c.has_text(&text), "{text}");
    }
    let high = c.fills().filter(|(_, col)| *col == LIMIT_HIGH).count();
    assert_eq!(high, 1, "only the window over 90 %");
    // Another agent's usage has no limits, and no empty block either.
    let mut other = st.clone();
    other.agent = Some(0);
    let s = view_summary(&d, &other);
    assert!(!record(WIDE, &s, &d, &other).has_text("PLAN LIMITS"));
}

#[test]
fn costs_are_shown_and_unknown_prices_are_not_invented() {
    let d = fixture();
    let st = state(Range::Days90);
    let s = view_summary(&d, &st);
    assert!(s.unpriced > 0);
    let c = record(WIDE, &s, &d, &st);
    let note = format!("{} turns have no price", format_count(s.unpriced));
    assert!(c.has_text(&note));
    let priceless = d.models.len() - 1;
    let line = s.models.iter().find(|m| m.id == priceless).unwrap();
    assert_eq!(format_cost(line.cost), "\u{2014}");
    let l = UsageLayout::compute(WIDE, &s, &st);
    let row = l.model_rows.iter().find(|(m, _)| *m == priceless).unwrap();
    assert!(c.texts_of("\u{2014}").any(|op| match op {
        Op::Text { r, .. } => rect_inside(*r, row.1),
        _ => false,
    }));
    let mut priced = s.clone();
    priced.unpriced = 0;
    assert!(record(WIDE, &priced, &d, &st).has_text("at API list prices"));
}

#[test]
fn a_narrow_list_gives_up_its_output_and_keeps_the_cost() {
    let d = fixture();
    let st = state(Range::Days7);
    let s = view_summary(&d, &st);
    let tall = RectF {
        h: 3000.0,
        ..NARROW
    };
    let c = record(tall, &s, &d, &st);
    assert_eq!(c.texts_of("est. cost").count(), 2);
    // Only the axis of TOKENS BY DAY still says it.
    assert_eq!(c.texts_of("output").count(), 1);
    assert_eq!(record(WIDE, &s, &d, &st).texts_of("output").count(), 3);
}

#[test]
fn the_empty_state_says_why() {
    let d = UsageData::default();
    let mut st = state(Range::Days7);
    st.empty = true;
    let s = view_summary(&d, &st);
    for (source, title, subtitle) in [
        (
            UsageSource::Reading,
            "Reading the agents\u{2019} logs\u{2026}",
            "Last 7 days \u{b7} reading\u{2026}",
        ),
        (UsageSource::Off, "Agent usage is off", "Last 7 days"),
        (
            UsageSource::Failed,
            "The agents\u{2019} logs could not be read",
            "Last 7 days",
        ),
    ] {
        st.source = source;
        let c = record(WIDE, &s, &d, &st);
        assert!(c.has_text(title) && c.has_text(subtitle), "{title}");
    }
}
