use dolf_window::{AccessFocus, AccessNode};

use super::super::{Range, UsageSource, fixture, view_summary};
use super::*;
use crate::access::tests::{check, only, tagged, target};
use crate::chrome::recorder::{Op, RecordingCanvas};
use crate::views::usage::draw_usage;

const PANE: RectF = RectF {
    x: 281.0,
    y: 44.0,
    w: 1280.0,
    h: 1400.0,
};

fn state() -> UsageViewState {
    UsageViewState {
        range: Range::Days30,
        agent: None,
        hover: None,
        pressed: None,
        scroll: 0.0,
        empty: false,
        source: UsageSource::Read("14:05".to_owned()),
    }
}

fn tree_in(pane: RectF, st: &UsageViewState) -> AccessTree {
    let data = fixture();
    let summary = view_summary(&data, st);
    let layout = UsageLayout::compute(pane, &summary, st);
    let mut tree = AccessTree::new(pane);
    tree.add_usage(&UsageAccess {
        layout: &layout,
        summary: &summary,
        data: &data,
        state: st,
        focused: true,
    });
    check(&tree);
    tree
}

fn hit_of(t: &AccessTree, n: &AccessNode) -> Option<UsageHit> {
    match target(t, n) {
        Some(AccessTarget::Usage(hit)) => Some(hit),
        _ => None,
    }
}

/// Every text the view draws on the screen, but its axes and units.
fn drawn(st: &UsageViewState) -> Vec<String> {
    let data = fixture();
    let summary = view_summary(&data, st);
    let layout = UsageLayout::compute(PANE, &summary, st);
    let mut c = RecordingCanvas::new(1.0);
    draw_usage(&mut c, &layout, &summary, &data, st);
    let text = |op| match op {
        Op::Text { s, .. } => Some(s),
        _ => None,
    };
    c.ops.into_iter().filter_map(text).collect()
}

#[test]
fn the_figures_are_there_as_text() {
    let st = state();
    let t = tree_in(PANE, &st);
    let all: String = t
        .nodes()
        .iter()
        .flat_map(|n| [n.name.as_str(), n.help, "\n"])
        .collect();
    // Labels of the axes and columns, and units that go with a figure.
    let axes = [
        "input",
        "output",
        "est. cost",
        "tasks",
        "time",
        "today",
        "less",
        "more",
        "esc",
        "29 days ago",
        "0",
        "6",
        "12",
        "18",
        "M",
        "T",
        "W",
        "F",
        "S",
    ];
    let mut looked = 0;
    for text in drawn(&st) {
        if axes.contains(&text.as_str()) {
            continue;
        }
        looked += 1;
        assert!(all.contains(&text), "{text:?} is not said:\n{all}");
    }
    assert!(looked > 40, "{looked}");
}

#[test]
fn the_period_is_a_choice() {
    let t = tree_in(PANE, &state());
    assert_eq!(
        only(&t, "usage-period").name,
        "Last 30 days \u{b7} updated 14:05"
    );
    let ranges = tagged(&t, "range-choice");
    let shown: Vec<_> = ranges
        .iter()
        .map(|n| (n.name.as_str(), n.selected))
        .collect();
    assert_eq!(
        shown,
        [
            ("7 days", Some(false)),
            ("30 days", Some(true)),
            ("90 days", Some(false)),
            ("All", Some(false)),
        ]
    );
    assert_eq!(hit_of(&t, ranges[3]), Some(UsageHit::Range(Range::All)));
    assert_eq!(only(&t, "usage-view").focus, AccessFocus::Has);
    assert_eq!(hit_of(&t, only(&t, "usage-close")), Some(UsageHit::Esc));
}

#[test]
fn an_agent_is_a_choice_that_can_be_undone() {
    let st = UsageViewState {
        agent: Some(1),
        ..state()
    };
    let t = tree_in(PANE, &st);
    let chosen: Vec<_> = tagged(&t, "agent-usage")
        .into_iter()
        .filter(|n| n.selected == Some(true))
        .collect();
    let [one] = chosen[..] else {
        panic!("{} chosen", chosen.len());
    };
    assert!(one.press, "a press on the chosen one shows them all again");
    assert_eq!(hit_of(&t, one), Some(UsageHit::Agent(1)));
    assert!(one.name.starts_with(&fixture().agents[1].0));
}

#[test]
fn without_data_it_says_why_and_no_figure() {
    let st = UsageViewState {
        empty: true,
        source: UsageSource::Off,
        ..state()
    };
    let t = tree_in(PANE, &st);
    let note = &only(&t, "usage-note").name;
    assert!(
        note.starts_with("Agent usage is off. Set agent_usage"),
        "{note}"
    );
    let figures = tagged(&t, "figure");
    assert_eq!(figures.len(), 5);
    assert_eq!(figures[0].name, "INPUT TOKENS \u{2014}");
    assert!(tagged(&t, "agent-usage").is_empty() && tagged(&t, "model-usage").is_empty());
}

/// What the scroll leaves out has no place, but it is said: a client does not have to scroll.
#[test]
fn what_is_scrolled_out_is_there_without_a_place() {
    let short = RectF { h: 356.0, ..PANE };
    let t = tree_in(short, &state());
    let rows = tagged(&t, "agent-usage");
    assert!(!rows.is_empty() && rows.iter().all(|n| n.rect.is_empty()));
    let end = UsageViewState {
        scroll: 900.0,
        ..state()
    };
    let t = tree_in(short, &end);
    assert!(tagged(&t, "figure").iter().all(|n| n.rect.is_empty()));
}

#[test]
fn it_holds_in_any_pane() {
    for (w, h) in [(359.0, 356.0), (120.0, 100.0), (0.0, 0.0)] {
        for scroll in [0.0, 700.0] {
            let st = UsageViewState { scroll, ..state() };
            let t = tree_in(RectF { w, h, ..PANE }, &st);
            assert_eq!(tagged(&t, "range-choice").len(), 4);
        }
    }
}

#[test]
fn an_element_and_the_pointer_hit_the_same() {
    let (data, st) = (fixture(), state());
    let l = UsageLayout::compute(PANE, &view_summary(&data, &st), &st);
    let t = tree_in(PANE, &st);
    let mut seen = 0;
    for n in t.nodes().iter().filter(|n| !n.rect.is_empty()) {
        if let Some(hit) = hit_of(&t, n) {
            let middle = (n.rect.x + n.rect.w / 2.0, n.rect.y + n.rect.h / 2.0);
            assert_eq!(l.hit(middle), Some(hit), "{}", n.tag);
            seen += 1;
        }
    }
    assert!(seen > 6, "{seen}");
}
