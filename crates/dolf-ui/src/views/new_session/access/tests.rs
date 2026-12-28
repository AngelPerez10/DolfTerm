use dolf_render::LogoId;
use dolf_window::{AccessFocus, AccessNode};

use super::*;
use crate::access::tests::{check, only, tagged, target};
use crate::chrome::recorder::RecordingCanvas;
use crate::text_field::TextField;
use crate::views::new_session::PromptState;

fn model() -> NewSessionModel {
    NewSessionModel {
        folder: r"C:\dev\DolfTerm".to_owned(),
        project: "DolfTerm".to_owned(),
        branch: Some("main".to_owned()),
        agents: vec![
            ("claude".to_owned(), LogoId::Claude),
            ("codex".to_owned(), LogoId::OpenAi),
        ],
        selected: Some(0),
        can_start: true,
        prompt: PromptState::Empty,
        problem: None,
        permissions: Permissions::Ask,
        menu: None,
        hover: None,
        pressed: None,
        focused: true,
    }
}

fn layout((w, h): (f32, f32), m: &NewSessionModel) -> NewSessionLayout {
    let pane = RectF {
        x: 281.0,
        y: 44.0,
        w,
        h,
    };
    NewSessionLayout::compute(pane, m, &mut RecordingCanvas::new(1.0))
}

fn tree_in(size: (f32, f32), m: &NewSessionModel, text: &str, typing: bool) -> AccessTree {
    let mut field = TextField::multi_line(4000);
    field.insert(text);
    let m = &NewSessionModel {
        prompt: if text.is_empty() {
            PromptState::Empty
        } else {
            PromptState::Written
        },
        ..m.clone()
    };
    let l = layout(size, m);
    let mut tree = AccessTree::new(l.pane);
    let prompt = FieldView {
        field: &field,
        last: None,
        focused: typing,
    };
    tree.add_new_session(&l, m, &prompt);
    check(&tree);
    tree
}

fn tree(m: &NewSessionModel) -> AccessTree {
    tree_in((1000.0, 700.0), m, "", true)
}

fn hit_of(t: &AccessTree, n: &AccessNode) -> Option<NewSessionHit> {
    match target(t, n) {
        Some(AccessTarget::NewSession(hit)) => Some(hit),
        _ => None,
    }
}

#[test]
fn the_view_says_the_folder_the_branch_and_what_enter_does() {
    let t = tree(&model());
    let folder = only(&t, "session-folder");
    assert_eq!(folder.name, r"C:\dev\DolfTerm");
    assert_eq!(folder.help, "Choose folder");
    assert_eq!(only(&t, "session-branch").name, "main");
    assert_eq!(only(&t, "prompt-note").name, "Enter opens a terminal");
    assert_eq!(hit_of(&t, folder), Some(NewSessionHit::Folder));
    let open = only(&t, "open-terminal");
    assert_eq!(hit_of(&t, open), Some(NewSessionHit::OpenTerminal));
}

#[test]
fn the_prompt_has_its_text_and_the_focus() {
    let t = tree_in((1000.0, 700.0), &model(), "fix it\nnow", true);
    let prompt = only(&t, "prompt");
    assert_eq!(prompt.name, "What should we build in DolfTerm?");
    assert_eq!(prompt.value.as_ref().unwrap().text, "fix it\nnow");
    assert_eq!(prompt.focus, AccessFocus::Has);
    assert_eq!(only(&t, "prompt-note").name, "Enter starts claude");
    assert_eq!(only(&t, "start-agent").help, "Enter");
    // Out of the prompt, the keys go to the view.
    let t = tree_in((1000.0, 700.0), &model(), "", false);
    assert_eq!(only(&t, "prompt").focus, AccessFocus::Can);
    assert_eq!(only(&t, "new-session-view").focus, AccessFocus::Has);
    // And nowhere if the window does not have the focus.
    let away = NewSessionModel {
        focused: false,
        ..model()
    };
    let t = tree_in((1000.0, 700.0), &away, "", false);
    assert!(t.nodes().iter().all(|n| n.focus != AccessFocus::Has));
}

#[test]
fn the_selectors_say_what_they_show_and_whether_they_are_open() {
    let shown = |t: &AccessTree, tag| {
        let n = only(t, tag);
        let value = n.value.as_ref().unwrap();
        assert!(!value.editable, "it is chosen, not written");
        (value.text.clone(), n.expanded, n.enabled)
    };
    let t = tree(&model());
    assert_eq!(shown(&t, "agent"), ("claude".into(), Some(false), true));
    assert_eq!(shown(&t, "model"), ("Default".into(), Some(false), false));
    let ask = ("Ask before changes".to_owned(), Some(false), true);
    assert_eq!(shown(&t, "permissions"), ask);
    assert_eq!(tagged(&t, "menu").len(), 0);
    let open = NewSessionModel {
        menu: Some(Menu::Permissions),
        ..model()
    };
    let t = tree(&open);
    assert_eq!(shown(&t, "permissions").1, Some(true));
    assert_eq!(shown(&t, "agent").1, Some(false));
}

#[test]
fn an_open_menu_has_its_rows_and_the_chosen_one() {
    let rows = |m: &NewSessionModel| -> Vec<(String, Option<bool>, Option<NewSessionHit>)> {
        let t = tree(m);
        let menu = only(&t, "menu").id;
        let rows = tagged(&t, "menu-item");
        assert!(rows.iter().all(|n| n.parent == Some(menu)));
        let row = |n: &&AccessNode| (n.name.clone(), n.selected, hit_of(&t, n));
        rows.iter().map(row).collect()
    };
    let menu = |menu| NewSessionModel {
        menu: Some(menu),
        ..model()
    };
    let items = tree(&menu(Menu::Permissions));
    assert!(tagged(&items, "menu-item").iter().all(|n| n.press));
    let agent = |i| Some(NewSessionHit::AgentItem(i));
    assert_eq!(
        rows(&menu(Menu::Agent)),
        [
            ("claude".into(), Some(true), agent(0)),
            ("codex".into(), Some(false), agent(1)),
        ]
    );
    let asks = |mode| Some(NewSessionHit::PermissionsItem(mode));
    assert_eq!(
        rows(&menu(Menu::Permissions)),
        [
            (
                "Ask before changes".into(),
                Some(true),
                asks(Permissions::Ask)
            ),
            (
                "Agent settings".into(),
                Some(false),
                asks(Permissions::Settings)
            ),
            ("Full access".into(), Some(false), asks(Permissions::Full)),
        ]
    );
    let nobody = NewSessionModel {
        agents: Vec::new(),
        selected: None,
        can_start: false,
        ..menu(Menu::Agent)
    };
    assert_eq!(rows(&nobody), [("No agents found".into(), None, None)]);
    let t = tree(&nobody);
    assert!(!only(&t, "menu-item").enabled && !only(&t, "start-agent").enabled);
    assert_eq!(only(&t, "agent").value.as_ref().unwrap().text, "No agent");
}

/// A client that kept a row of a menu does not press the one in its place in the other.
#[test]
fn the_rows_of_two_menus_are_not_the_same_ones() {
    let ids = |menu| -> Vec<_> {
        let open = NewSessionModel {
            menu: Some(menu),
            ..model()
        };
        let t = tree(&open);
        tagged(&t, "menu-item").iter().map(|n| n.id).collect()
    };
    let agents = ids(Menu::Agent);
    assert_eq!(agents.len(), 2);
    let modes = ids(Menu::Permissions);
    assert!(agents.iter().all(|id| !modes.contains(id)));
}

/// The view of the smallest window and shorter, with either menu: `check` looks at every place.
#[test]
fn it_holds_in_any_pane() {
    for size in [(359.0, 356.0), (120.0, 100.0), (0.0, 0.0)] {
        for menu in [None, Some(Menu::Agent), Some(Menu::Permissions)] {
            let t = tree_in(size, &NewSessionModel { menu, ..model() }, "x", true);
            assert_eq!(tagged(&t, "prompt").len(), 1);
        }
    }
}

#[test]
fn an_element_and_the_pointer_hit_the_same() {
    let m = model();
    let (l, t) = (layout((1000.0, 700.0), &m), tree(&m));
    let mut seen = 0;
    for n in t.nodes().iter().filter(|n| !n.rect.is_empty()) {
        if let Some(hit) = hit_of(&t, n) {
            let middle = (n.rect.x + n.rect.w / 2.0, n.rect.y + n.rect.h / 2.0);
            assert_eq!(l.hit(&m, middle), Some(hit), "{}", n.tag);
            seen += 1;
        }
    }
    assert_eq!(seen, 7);
}
