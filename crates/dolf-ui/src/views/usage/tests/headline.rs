//! The cards, the plan limits and the empty state.

use dolf_render::{Canvas, RectF, TextStyle};

use super::{NARROW, WIDE, assert_all_inside, draw_checked, record, rect_inside, state};
use crate::chrome::recorder::{Op, RecordingCanvas};
use crate::chrome::theme::{
    AGENT_BAR, DELTA_BG, INPUT_BAR, OUTPUT_BAR, PROVIDER_ANTHROPIC, PROVIDER_GOOGLE,
    PROVIDER_OPENAI, PROVIDER_OTHER, SURFACE_2, USAGE_MINI, USAGE_WARNING,
};
use crate::views::usage::{
    Cost, Range, UsageData, UsageLayout, UsageSource, draw_usage, fixture, format_cost,
    format_count, format_duration, format_tokens, summarize, view_summary,
};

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
            USAGE_MINI,
            INPUT_BAR,
            OUTPUT_BAR,
            AGENT_BAR,
            PROVIDER_ANTHROPIC,
            PROVIDER_OPENAI,
            PROVIDER_GOOGLE,
            PROVIDER_OTHER,
            USAGE_WARNING,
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
    // In a card this narrow the long labels give way to their short form.
    let labels = ["INPUT", "OUTPUT", "EST. COST", "TASKS", "AGENT TIME"];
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
        let txt = crate::views::usage::format_delta(kpi.delta_pct.unwrap());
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

/// Where the pill of each card is, from the corner of its card.
fn pill_offsets(pane: RectF) -> Vec<(f32, f32)> {
    let data = fixture();
    let st = state(Range::Days7);
    let sum = view_summary(&data, &st);
    let lay = UsageLayout::compute(pane, &sum, &st);
    let canvas = draw_checked(&lay, &sum, &data, &st);
    let offset = |delta: i32, card: RectF| {
        let txt = crate::views::usage::format_delta(delta);
        let pill = canvas.ops.iter().find_map(|op| match op {
            Op::Text { r, s, .. } if *s == txt && rect_inside(*r, card) => Some(*r),
            _ => None,
        });
        let pill = pill.expect("a pill in every card");
        // From the right edge beside the label, from the left one on its own line.
        let right = card.x + card.w - pill.x - pill.w;
        (right.min(pill.x - card.x), pill.y - card.y)
    };
    let kpis = [sum.input, sum.output, sum.cost, sum.tasks, sum.agent_ms];
    let cards = kpis.iter().zip(lay.kpis);
    cards
        .map(|(kpi, card)| offset(kpi.delta_pct.unwrap(), card))
        .collect()
}

#[test]
fn the_pill_sits_in_the_same_spot_in_every_card() {
    for w in [359.0, 700.0, 940.0, 1000.0, 1280.0, 1900.0] {
        let offsets = pill_offsets(RectF { w, ..WIDE });
        for at in &offsets {
            assert!((at.0 - offsets[0].0).abs() < 0.01, "{w}: {offsets:?}");
            assert!((at.1 - offsets[0].1).abs() < 0.01, "{w}: {offsets:?}");
        }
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
    let high = c.fills().filter(|(_, col)| *col == USAGE_WARNING).count();
    assert_eq!(high, 1, "only the window over 90 %");
    let mut other = st.clone();
    other.agent = Some(0);
    let s = view_summary(&d, &other);
    let claude = record(WIDE, &s, &d, &other);
    assert!(claude.has_text("PLAN LIMITS"));
    assert!(claude.has_text("64% used") && claude.has_text("resets 15:40"));
    assert!(!claude.has_text("92% used"));
    // A third agent has no reported limit, and no empty block either.
    other.agent = Some(2);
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

/// The texts drawn inside `r`, with whether each is whole.
fn texts_in(c: &mut RecordingCanvas, r: RectF) -> Vec<(String, TextStyle, bool)> {
    let texts: Vec<_> = c
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Text {
                r: at,
                s,
                style,
                drawn,
                ..
            } if rect_inside(*at, r) => Some((s.clone(), *style, *drawn)),
            _ => None,
        })
        .collect();
    texts
        .into_iter()
        .map(|(s, style, drawn)| {
            let whole = drawn + 0.01 >= c.measure(&s, style);
            (s, style, whole)
        })
        .collect()
}

/// An amount cut short reads as another one.
#[test]
fn no_card_ever_cuts_a_number() {
    let d = fixture();
    let st = state(Range::Days7);
    let mut s = view_summary(&d, &st);
    s.unpriced = 1234;
    s.tasks.value = 1_234_567;
    for (nano, cost) in [
        (123_450_000_000, "\u{2265}$123.45"),
        (12_345_000_000_000, "\u{2265}$12,345"),
        (999_999_000_000_000, "\u{2265}$999,999"),
    ] {
        s.cost.value = nano;
        for w in [359.0, 480.0, 700.0, 940.0, 1280.0, 1900.0] {
            let lay = UsageLayout::compute(RectF { w, ..WIDE }, &s, &st);
            let mut c = draw_checked(&lay, &s, &d, &st);
            let mut styles = Vec::new();
            for (i, card) in lay.kpis.into_iter().enumerate() {
                let texts = texts_in(&mut c, card);
                assert!(texts.iter().all(|t| t.2), "{w}: {texts:?}");
                assert!(
                    i != 2 || texts.iter().any(|t| t.0 == cost),
                    "{w}: {texts:?}"
                );
                let value = |t: &&(String, TextStyle, bool)| {
                    matches!(t.1, TextStyle::Kpi | TextStyle::KpiSmall)
                };
                styles.extend(texts.iter().find(value).map(|t| t.1));
            }
            assert_eq!(styles, [styles[0]; 5], "{w}: one size for the row");
        }
    }
}

#[test]
fn two_windows_of_one_model_are_told_apart_at_any_width() {
    let mut d = fixture();
    let model = "gpt-6-codex-spark-with-a-name-as-long-as-they-are-allowed-to-be0";
    let windows = ["5 hours", "weekly"].map(|w| format!("{w} \u{b7} {model}"));
    for (limit, window) in d.limits.iter_mut().zip(&windows) {
        limit.window.clone_from(window);
    }
    let st = state(Range::Days7);
    let s = view_summary(&d, &st);
    for (w, whole) in [(359.0, false), (700.0, false), (1280.0, true)] {
        let lay = UsageLayout::compute(RectF { w, ..WIDE }, &s, &st);
        let mut c = draw_checked(&lay, &s, &d, &st);
        for ((_, row), window) in lay.limit_rows.iter().zip(["5 hours", "weekly"]) {
            let agent = &d.agents[1].0;
            let start = c.measure(
                &format!("{agent} \u{b7} {window} \u{2026}"),
                TextStyle::Body,
            );
            let name = c.ops.iter().find_map(|op| match op {
                Op::Text { r, s, drawn, .. } if rect_inside(*r, *row) && s.contains(model) => {
                    Some((s.clone(), *drawn))
                }
                _ => None,
            });
            let (name, drawn) = name.unwrap();
            assert!(drawn >= start, "{w}: only {drawn} of {name}");
            assert!(!whole || drawn >= c.measure(&name, TextStyle::Body), "{w}");
        }
    }
}

#[test]
fn plan_section_remains_available_without_a_running_agent_or_recent_turns() {
    let mut d = fixture();
    d.records.clear();
    let mut st = state(Range::Days7);
    st.source = crate::views::usage::UsageSource::Read("10:35".into());
    let s = view_summary(&d, &st);
    let c = record(WIDE, &s, &d, &st);
    assert!(c.has_text("PLAN LIMITS") && c.has_text("38% used"));
    d.limits.clear();
    st.empty = true;
    let s = view_summary(&d, &st);
    let c = record(WIDE, &s, &d, &st);
    assert!(c.has_text("PLAN LIMITS") && c.has_text("No current plan limits reported"));
    assert!(!c.has_text("0% used"));
}

#[test]
fn a_small_window_exposes_both_accounts_before_the_first_scroll() {
    let pane = RectF {
        x: 281.0,
        y: 44.0,
        w: 519.0,
        h: 496.0,
    };
    let mut st = state(Range::Days7);
    st.source = UsageSource::Read("10:35".into());
    let mut d = fixture();
    for with_history in [true, false] {
        if !with_history {
            d.records.clear();
        }
        let s = view_summary(&d, &st);
        let l = UsageLayout::compute(pane, &s, &st);
        let c = draw_checked(&l, &s, &d, &st);
        assert_eq!(l.limit_rows.len(), 4);
        assert!(l.limit_rows.iter().all(|&(_, r)| rect_inside(r, pane)));
        assert!(l.limits.body.y + l.limits.body.h < l.kpis[0].y);
        for label in ["PLAN LIMITS", "64% used", "92% used"] {
            assert!(c.has_text(label), "{label}");
        }
        if !with_history {
            assert!(c.has_text("—"));
            assert!(!c.has_text("$0.00"));
        }
    }
    d.limits.clear();
    st.empty = true;
    let s = view_summary(&d, &st);
    let c = record(pane, &s, &d, &st);
    assert!(c.has_text("PLAN LIMITS"));
    assert!(c.has_text("No current plan limits reported"));
}
