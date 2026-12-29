//! Where things go: narrow panes, scroll, hits and degenerate sizes.

use dolf_render::{LogoId, RectF};

use super::{NARROW, WIDE, assert_all_inside, centre, draw_checked, record, rect_inside, state};
use crate::chrome::recorder::Op;
use crate::chrome::theme::TOOLTIP_BG;
use crate::views::usage::layout::visible;
use crate::views::usage::{
    Provider, Range, UsageData, UsageHit, UsageLayout, UsageLimit, UsageRecord, clamp_scroll,
    fixture, view_summary,
};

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
    assert!(l.kpis[2].y >= l.kpis[0].y + 68.0);
    assert!((l.kpis[0].x - l.kpis[2].x).abs() < f32::EPSILON);
    assert!((l.kpis[0].h - 68.0).abs() < f32::EPSILON);
    assert!(l.kpis[4].y > l.kpis[3].y && (l.kpis[4].w - l.tokens.head.w).abs() < 0.01);
    // Rows stacked.
    assert!(l.heat.head.y >= l.tokens.body.y + l.tokens.body.h);
    assert!(l.agents.head.y >= l.models.body.y + l.models.body.h);
    // 16 DIP side margins in compact panes and 32 DIP at medium widths.
    assert!((l.kpis[0].x - (NARROW.x + 16.0)).abs() < f32::EPSILON);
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
fn limits_balance_across_rows_and_leave_room_for_the_charts() {
    let mut data = fixture();
    let view = state(Range::Days7);
    for (n, width, cols) in [
        (4, 359.0, 1),
        (4, 700.0, 2),
        (4, 1130.0, 2),
        (4, 1400.0, 4),
        (3, 1130.0, 3),
        (3, 940.0, 3),
        (3, 368.0, 1),
    ] {
        data.limits.truncate(n);
        let sum = view_summary(&data, &view);
        let pane = RectF {
            w: width,
            h: 760.0,
            ..WIDE
        };
        let layout = UsageLayout::compute(pane, &sum, &view);
        assert_eq!(layout.limit_rows.len(), n);
        let limits = layout.limits.body;
        assert!(limits.y + limits.h < layout.kpis[0].y);
        for (i, &(id, cell)) in layout.limit_rows.iter().enumerate() {
            assert_eq!(id, i);
            assert!(rect_inside(cell, limits));
            assert!(rect_inside(cell, pane));
            if i % cols != 0 {
                let previous = layout.limit_rows[i - 1].1;
                assert!(previous.x + previous.w < cell.x);
                assert!((previous.y - cell.y).abs() < 0.01);
            } else if i > 0 {
                let previous = layout.limit_rows[i - cols].1;
                assert!(previous.y + previous.h < cell.y);
                assert!((previous.x - cell.x).abs() < 0.01);
            }
        }
        if n == 3 {
            assert!(rect_inside(layout.tokens.body, pane));
        }
        let canvas = draw_checked(&layout, &sum, &data, &view);
        for limit in &data.limits {
            assert!(canvas.has_text(&format!("resets {}", limit.resets)));
        }
    }
}

#[test]
fn chart_panels_scale_and_clip_at_fractional_positions() {
    use crate::chrome::theme::{CARD_BG, CARD_STROKE, HEAT};
    let data = fixture();
    let mut view = state(Range::Days30);
    let sum = view_summary(&data, &view);
    for width in [
        359.2, 599.5, 671.2, 940.0, 1023.5, 1024.0, 1304.0, 1640.0, 1920.0,
    ] {
        let pane = RectF {
            w: width,
            h: 139.5,
            ..WIDE
        };
        view.scroll = 0.0;
        let start = UsageLayout::compute(pane, &sum, &view);
        for offset in [-15.25, 12.75, 44.5] {
            view.scroll = start.heat.head.y - pane.y + offset;
            let layout = UsageLayout::compute(pane, &sum, &view);
            let c = draw_checked(&layout, &sum, &data, &view);
            assert_all_inside(&c, pane);
            for color in [CARD_BG, CARD_STROKE] {
                assert!(
                    c.fills()
                        .any(|(r, col)| col == color && r.w > layout.heat.body.w)
                );
            }
            let cell_height = if width >= 1640.0 { 17.0 } else { 11.0 };
            assert!(
                c.fills()
                    .any(|(r, col)| HEAT.contains(&col) && r.h >= cell_height)
            );
        }
    }
}

#[test]
fn usage_headings_and_paired_rows_share_their_edges() {
    let data = fixture();
    let view = state(Range::Days7);
    let sum = view_summary(&data, &view);
    for w in [359.0, 700.0, 1024.0, 1130.0, 1636.0] {
        let pane = RectF {
            w,
            h: 2300.0,
            ..WIDE
        };
        let l = UsageLayout::compute(pane, &sum, &view);
        let c = draw_checked(&l, &sum, &data, &view);
        for label in ["Agent usage", "PLAN LIMITS", "TOKENS BY DAY", "MODELS"] {
            let Some(Op::Text { r, .. }) = c.texts_of(label).next() else {
                panic!("missing {label} at {w}");
            };
            assert!((r.x - l.kpis[0].x).abs() < 0.01, "{w} {label}");
        }
        if w < 1024.0 {
            continue;
        }
        let headers: Vec<_> = c
            .texts_of("est. cost")
            .filter_map(|op| match op {
                Op::Text { r, .. } => Some(r.y),
                _ => None,
            })
            .collect();
        assert_eq!(headers.len(), 2);
        assert!((headers[0] - headers[1]).abs() < 0.01);
        assert!((l.heat.head.x - l.agents.head.x).abs() < 0.01);
        assert!(l.agent_note.y + l.agent_note.h <= headers[1]);
        for (&(m, left), &(a, right)) in l.model_rows.iter().zip(&l.agent_rows) {
            assert!((left.y - right.y).abs() < 0.01);
            assert!((left.h - right.h).abs() < 0.01);
            assert_eq!(l.hit(centre(left)), Some(UsageHit::Model(m)));
            assert_eq!(l.hit(centre(right)), Some(UsageHit::Agent(a)));
        }
    }
}

#[test]
fn narrow_explanation_and_daily_summary_keep_their_whole_text() {
    use crate::views::usage::texts;
    use dolf_render::Canvas;
    for w in [320.0, 359.0] {
        let pane = RectF {
            w,
            h: 2200.0,
            ..WIDE
        };
        let mut view = state(Range::All);
        let data = fixture();
        let sum = view_summary(&data, &view);
        let mut c = record(pane, &sum, &data, &view);
        let summary = texts::tokens_summary(&sum, false);
        let Some(Op::Text {
            r, style, drawn, ..
        }) = c.texts_of(&summary).next().cloned()
        else {
            panic!("missing daily summary");
        };
        assert!(drawn <= r.w && drawn >= c.measure(&summary, style));
        view.empty = true;
        let empty = UsageData::default();
        let s = view_summary(&empty, &view);
        let l = UsageLayout::compute(pane, &s, &view);
        let c = draw_checked(&l, &s, &empty, &view);
        let (title, detail) = texts::empty_note(&view.source);
        let words: Vec<_> = c
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Text { r, s, .. } if rect_inside(*r, l.empty_note) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(words.join(" "), format!("{title} {detail}"));
        assert!(l.empty_note.y + l.empty_note.h < l.limits.head.y);
    }
}

#[test]
fn four_models_and_two_agents_fit_without_scrolling_at_desktop_size() {
    let mut data = fixture();
    data.limits.truncate(3);
    let view = state(Range::Days7);
    let mut sum = view_summary(&data, &view);
    sum.models.truncate(4);
    sum.agents.truncate(2);
    let pane = RectF {
        w: 1130.0,
        h: 760.0,
        ..WIDE
    };
    let l = UsageLayout::compute(pane, &sum, &view);
    assert_eq!(
        (l.limit_rows.len(), l.model_rows.len(), l.agent_rows.len()),
        (3, 4, 2)
    );
    assert!(l.content_h <= pane.h);
    for &(_, row) in l.model_rows.iter().chain(&l.agent_rows) {
        assert!(rect_inside(row, pane));
    }
}
