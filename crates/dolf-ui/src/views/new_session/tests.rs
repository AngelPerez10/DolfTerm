mod asking;

use dolf_render::{Canvas, LogoId, RectF};

use super::*;
use crate::chrome::recorder::{Op, RecordingCanvas};
use crate::chrome::theme::LIMIT_HIGH;
use crate::text_field::{FieldView, TextField};

fn model() -> NewSessionModel {
    NewSessionModel {
        folder: r"C:\dev\DolfTerm".to_owned(),
        project: "DolfTerm".to_owned(),
        branch: None,
        agents: vec![
            ("claude".to_owned(), LogoId::Claude),
            ("codex".to_owned(), LogoId::OpenAi),
        ],
        selected: Some(0),
        can_start: true,
        prompt: PromptState::Empty,
        permissions: Permissions::Ask,
        menu: None,
        problem: None,
        hover: None,
        pressed: None,
        focused: true,
    }
}

fn pane(w: f32) -> RectF {
    RectF {
        x: 0.0,
        y: 44.0,
        w,
        h: 700.0,
    }
}

fn drawn(m: &NewSessionModel, w: f32) -> (NewSessionLayout, RecordingCanvas) {
    with_prompt(m, w, "")
}

fn with_prompt(m: &NewSessionModel, w: f32, text: &str) -> (NewSessionLayout, RecordingCanvas) {
    let mut field = TextField::multi_line(4000);
    field.insert(text);
    let m = &NewSessionModel {
        prompt: PromptState::of(text, 4000),
        ..m.clone()
    };
    let mut c = RecordingCanvas::new(1.0);
    let l = NewSessionLayout::compute(pane(w), m, &mut c);
    let prompt = FieldView {
        field: &field,
        last: None,
        focused: true,
    };
    let _ = draw_new_session(&mut c, &l, m, &prompt);
    (l, c)
}

fn center(r: RectF) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

#[test]
fn bottom_row_stays_in_the_column_at_min_width() {
    let mut m = model();
    m.agents = vec![("antigravity".to_owned(), LogoId::Antigravity)];
    m.selected = Some(0);
    m.menu = Some(Menu::Agent);
    let (l, _) = drawn(&m, 360.0);
    for r in [l.agent, l.model, l.permissions]
        .into_iter()
        .chain(l.menu.clone())
    {
        assert!(r.x >= l.column.x - 0.01 && r.x + r.w <= l.column.x + l.column.w + 0.01);
    }
    assert!(l.model.w == 0.0, "the model goes first");
    let closed = NewSessionModel {
        menu: None,
        ..m.clone()
    };
    assert_eq!(l.hit(&closed, (l.permissions.x, l.permissions.y)), None);
}

#[test]
fn tiny_pane_draws_nothing_outside() {
    let mut m = model();
    m.branch = Some("main".to_owned());
    m.menu = Some(Menu::Agent);
    let (l, _) = drawn(&m, 40.0);
    let p = RectF {
        x: 0.0,
        y: 44.0,
        w: 40.0,
        h: 40.0,
    };
    let mut rects = vec![
        l.column,
        l.folder,
        l.open_terminal,
        l.prompt,
        l.send,
        l.agent,
        l.model,
        l.permissions,
    ];
    rects.extend(l.branch);
    rects.extend(l.menu.clone());
    for r in rects {
        assert!(r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite());
        // Content is taller than a tiny pane, so only the horizontal extent is bounded.
        assert!(r.x >= p.x - 0.01 && r.x + r.w <= p.x + p.w + 0.01, "{r:?}");
    }
}

#[test]
fn placeholder_names_the_project() {
    let (_, c) = drawn(&model(), 1000.0);
    assert!(c.has_text("What should we build in DolfTerm?"));
}

#[test]
fn the_prompt_shows_its_text_over_the_note() {
    let (l, c) = with_prompt(&model(), 1000.0, "add a search bar\nand tests\n3\n4\nlast");
    assert!(!c.has_text("What should we build in DolfTerm?"));
    // The caret is at the end: the last three lines are in sight.
    for (line, shown) in [("add a search bar", false), ("3", true), ("last", true)] {
        assert_eq!(c.has_text(line), shown, "{line}");
    }
    let note = c.texts_of("Enter starts claude").next();
    let Some(Op::Text { r: note, .. }) = note else {
        panic!("the note is always there")
    };
    for line in ["3", "4", "last"] {
        let Some(Op::Text { r, .. }) = c.texts_of(line).next() else {
            panic!("{line}")
        };
        assert!(r.y >= l.prompt.y && r.y + r.h <= note.y, "{line}: {r:?}");
    }
}

#[test]
fn branch_chip_only_when_known() {
    let mut m = model();
    let (l, c) = drawn(&m, 1000.0);
    assert!(l.branch.is_none());
    assert!(!c.has_text("main"));
    m.branch = Some("main".to_owned());
    let (l, c) = drawn(&m, 1000.0);
    assert!(l.branch.is_some());
    assert!(c.has_text("main"));
}

#[test]
fn open_terminal_is_right_aligned_in_the_column() {
    let (l, c) = drawn(&model(), 1000.0);
    assert!((l.open_terminal.x + l.open_terminal.w - (l.column.x + l.column.w)).abs() < 0.01);
    assert!(c.has_text("Open terminal"));
}

#[test]
fn column_is_centered_and_bounded() {
    let mut c = RecordingCanvas::new(1.0);
    let l = NewSessionLayout::compute(pane(1000.0), &model(), &mut c);
    assert!((l.column.w - 768.0).abs() < 0.01);
    assert!((l.column.x - 116.0).abs() < 0.01);
    let l = NewSessionLayout::compute(pane(400.0), &model(), &mut c);
    assert!((l.column.w - 344.0).abs() < 0.01);
    assert!((l.column.x - 28.0).abs() < 0.01);
}

#[test]
fn menu_lists_detected_agents_and_hits_them() {
    let mut m = model();
    m.menu = Some(Menu::Agent);
    let (l, _) = drawn(&m, 1000.0);
    assert_eq!(l.menu.len(), 2);
    assert_eq!(
        l.hit(&m, center(l.menu[1])),
        Some(NewSessionHit::AgentItem(1))
    );
    assert_eq!(l.hit(&m, center(l.prompt)), None);
    assert_eq!(
        l.hit(&m, center(l.agent)),
        Some(NewSessionHit::AgentSelector)
    );
    m.menu = None;
    assert_eq!(l.hit(&m, center(l.prompt)), Some(NewSessionHit::Prompt));
}

fn eight_agents() -> NewSessionModel {
    let mut m = model();
    m.agents = (0..8)
        .map(|i| (format!("agent{i}"), LogoId::Claude))
        .collect();
    m.selected = Some(7);
    m.menu = Some(Menu::Agent);
    m
}

/// Every menu row lies inside `pane` and answers its own hit.
fn menu_fits(l: &NewSessionLayout, m: &NewSessionModel, pane: RectF) {
    assert_eq!(l.menu.len(), m.agents.len());
    for (i, r) in l.menu.iter().enumerate() {
        assert!(
            r.y >= pane.y - 0.01 && r.y + r.h <= pane.y + pane.h + 0.01,
            "row {i} {r:?} outside {pane:?}"
        );
        assert_eq!(l.hit(m, center(*r)), Some(NewSessionHit::AgentItem(i)));
    }
}

#[test]
fn agent_menu_stays_in_the_pane_at_the_minimum_height() {
    let m = eight_agents();
    let mut c = RecordingCanvas::new(1.0);
    // The smallest client area is 640 x 400 DIP: a pane of 356 DIP under the title bar.
    let small = RectF {
        x: 0.0,
        y: 44.0,
        w: 640.0,
        h: 356.0,
    };
    let l = NewSessionLayout::compute(small, &m, &mut c);
    menu_fits(&l, &m, small);
    // At 600 DIP it does not fit below the selector, but it does above.
    let mid = RectF { h: 556.0, ..small };
    let l = NewSessionLayout::compute(mid, &m, &mut c);
    menu_fits(&l, &m, mid);
    assert!(l.menu[7].y + l.menu[7].h <= l.agent.y, "opens upward");
    // With room below it opens below, as before.
    let tall = RectF { h: 900.0, ..small };
    let l = NewSessionLayout::compute(tall, &m, &mut c);
    menu_fits(&l, &m, tall);
    assert!(l.menu[0].y >= l.agent.y + l.agent.h, "opens downward");
}

#[test]
fn no_agents_shows_a_disabled_row() {
    let mut m = model();
    m.agents.clear();
    m.selected = None;
    m.menu = Some(Menu::Agent);
    let (l, c) = drawn(&m, 1000.0);
    assert!(c.has_text("No agents found"));
    assert_eq!(l.menu.len(), 1);
    assert_eq!(l.hit(&m, center(l.menu[0])), None);
}

#[test]
fn model_and_permissions_never_invent_options() {
    let (l, c) = drawn(&model(), 1000.0);
    assert!(c.has_text("Default"));
    assert!(c.has_text("Ask before changes"));
    for name in ["Opus", "Sonnet", "Haiku", "GPT", "Gemini 2"] {
        assert!(
            !c.ops
                .iter()
                .any(|op| matches!(op, Op::Text { s, .. } if s.contains(name)))
        );
    }
    let m = model();
    assert_eq!(l.hit(&m, center(l.model)), Some(NewSessionHit::Model));
    assert_eq!(
        l.hit(&m, center(l.permissions)),
        Some(NewSessionHit::PermissionsSelector)
    );
}

#[test]
fn long_folder_is_trimmed_before_the_button() {
    let mut m = model();
    m.folder = format!("C:\\{}", "a".repeat(300));
    let (l, c) = drawn(&m, 1000.0);
    assert!(l.folder.x + l.folder.w <= l.open_terminal.x);
    let text = c
        .ops
        .iter()
        .find_map(|op| match op {
            Op::Text { r, s, .. } if *s == m.folder => Some(*r),
            _ => None,
        })
        .expect("folder text");
    assert!(text.x + text.w <= l.open_terminal.x);
}

#[test]
fn short_folder_and_no_agent_are_drawn_whole() {
    let mut m = model();
    m.folder = "C:/a".to_owned();
    m.selected = None;
    let (_, mut c) = drawn(&m, 1000.0);
    for s in ["C:/a", "No agent", "Open terminal"] {
        let op = c.texts_of(s).next().cloned().expect(s);
        let Op::Text { drawn, style, .. } = op else {
            unreachable!()
        };
        let full = c.measure(s, style);
        assert!((drawn - full).abs() < 0.01, "{s}: drew {drawn} of {full}");
    }
}
