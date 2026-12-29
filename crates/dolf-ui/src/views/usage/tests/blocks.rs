//! The charts, the lists and the tooltip.

use dolf_render::{Color, LogoId, RectF, TextStyle};

use super::{
    NARROW, WIDE, assert_all_inside, centre, draw_checked, record, rect_inside, state, text_color,
};
use crate::chrome::recorder::Op;
use crate::chrome::theme::{
    HEAT, PROVIDER_ANTHROPIC, PROVIDER_GOOGLE, PROVIDER_OPENAI, PROVIDER_OTHER, SESSION_ACTIVE,
    TEXT, TEXT_SECONDARY, TOOLTIP_BG,
};
use crate::views::usage::{
    Provider, Range, UsageData, UsageHit, UsageLayout, UsageLine, UsageRecord, fixture, summarize,
    view_summary,
};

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
                    && (r.h - 11.0).abs() < f32::EPSILON =>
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
    assert!(c.fills().any(|(r, col)| r == row && col == SESSION_ACTIVE));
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
    assert!(c.fills().any(|(r, col)| r == row && col == SESSION_ACTIVE));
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
                if *c == HEAT[5] && (r.h - 11.0).abs() < f32::EPSILON)
        })
        .count();
    assert_eq!(top, 2);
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
fn token_bars_retain_the_visible_part_at_both_edges() {
    use crate::chrome::theme::{INPUT_BAR, OUTPUT_BAR};
    let data = fixture();
    let mut st = state(Range::Days7);
    let sum = view_summary(&data, &st);
    let layout = UsageLayout::compute(WIDE, &sum, &st);
    let body = layout.tokens.body;
    let baseline = body.y + crate::views::usage::layout::TOKENS_IN_H;
    // Only a strip across the zero line is in view.
    let pane = RectF { h: 41.0, ..WIDE };
    st.scroll = baseline - pane.y - 20.0;
    let c = record(pane, &sum, &data, &st);
    assert_all_inside(&c, pane);
    for (color, top) in [(INPUT_BAR, pane.y), (OUTPUT_BAR, pane.y + 21.0)] {
        assert!(
            c.fills().any(|(r, col)| col == color
                && (r.y - top).abs() < 0.01
                && (r.h - 20.0).abs() < 0.01)
        );
    }
    assert!(!c.has_text("input") && !c.has_text("output"));
}

#[test]
fn quota_and_agent_bars_use_the_same_colors_until_the_warning_threshold() {
    use crate::chrome::theme::{USAGE_TRACK, USAGE_WARNING};
    let mut data = fixture();
    data.limits[0].used_permille = 899;
    data.limits[1].used_permille = 900;
    data.limits[3].used_permille = 1200;
    let view = state(Range::Days7);
    let sum = view_summary(&data, &view);
    let layout = UsageLayout::compute(WIDE, &sum, &view);
    let canvas = draw_checked(&layout, &sum, &data, &view);
    let find = |cell, color| {
        canvas
            .fills()
            .find(|&(r, c)| c == color && rect_inside(r, cell))
            .unwrap_or_else(|| panic!("missing {color:?} in {cell:?}"))
            .0
    };
    let colors = [
        PROVIDER_ANTHROPIC,
        USAGE_WARNING,
        PROVIDER_OPENAI,
        USAGE_WARNING,
    ];
    for &(id, cell) in &layout.limit_rows {
        let track = find(cell, USAGE_TRACK);
        let fill = find(cell, colors[id]);
        let expected = [0.899, 0.9, 0.38, 1.0][id];
        assert!((fill.w - expected * track.w).abs() < 0.01);
        assert!((fill.x - track.x).abs() < 0.01);
    }
    assert_eq!(text_color(&canvas, "120% used"), Some(USAGE_WARNING));
    for (agent, color) in [PROVIDER_ANTHROPIC, PROVIDER_OPENAI]
        .into_iter()
        .enumerate()
    {
        let row = layout
            .agent_rows
            .iter()
            .find(|(id, _)| *id == agent)
            .unwrap()
            .1;
        assert!(find(row, color).w > 0.0);
    }
}

#[test]
fn every_provider_share_fits_the_narrow_legend() {
    use crate::views::usage::{layout::providers_legend, texts::provider_share};
    use dolf_render::Canvas;
    let d = fixture();
    let st = state(Range::Days7);
    let s = view_summary(&d, &st);
    for w in [320.0, 359.0, 448.0, 700.0, 1280.0] {
        let pane = RectF {
            w,
            h: 2600.0,
            ..WIDE
        };
        let l = UsageLayout::compute(pane, &s, &st);
        let legend = providers_legend(l.models.body);
        let mut c = draw_checked(&l, &s, &d, &st);
        let mut labels: Vec<RectF> = Vec::new();
        for (provider, share) in s.providers {
            let label = provider_share(provider, share);
            let Some(Op::Text {
                r, drawn, style, ..
            }) = c.texts_of(&label).next().cloned()
            else {
                panic!("missing {label} at {w}");
            };
            assert!(rect_inside(r, legend));
            assert!(drawn >= c.measure(&label, style));
            for old in &labels {
                assert!(old.x + old.w <= r.x || old.y + old.h <= r.y);
            }
            labels.push(r);
        }
        assert_eq!(labels.len(), 4);
    }
}

#[test]
fn plan_percentages_anchor_to_the_track_at_each_scale() {
    use crate::chrome::recorder::RecordingCanvas;
    use crate::chrome::theme::USAGE_TRACK;
    use crate::views::usage::{draw::draw_all, texts::limit_state};
    use dolf_render::Canvas;
    let mut d = fixture();
    d.limits[3].used_permille = 1200;
    let st = state(Range::Days7);
    let s = view_summary(&d, &st);
    for w in [359.0, 700.0, 1130.0, 1400.0] {
        let pane = RectF { w, ..WIDE };
        let l = UsageLayout::compute(pane, &s, &st);
        for scale in [1.0, 1.25, 1.5] {
            let mut c = RecordingCanvas::new(scale);
            assert_eq!(draw_all(&mut c, &l, &s, &d, &st), 0);
            for &(i, cell) in &l.limit_rows {
                let [used, reset] = limit_state(&d.limits[i]);
                let Some(Op::Text {
                    r, style, drawn, ..
                }) = c.texts_of(&used).next().cloned()
                else {
                    panic!("missing {used}");
                };
                assert_eq!(style, TextStyle::KpiSmall);
                assert!(drawn >= c.measure(&used, style));
                assert!(c.has_text(&reset));
                let track = c
                    .fills()
                    .find(|&(bar, col)| col == USAGE_TRACK && rect_inside(bar, cell))
                    .unwrap()
                    .0;
                assert!((r.x + r.w - track.x - track.w).abs() < 0.01);
                assert!((track.w - cell.w).abs() < 0.01);
                assert!(r.y + r.h <= track.y);
            }
        }
    }
}
