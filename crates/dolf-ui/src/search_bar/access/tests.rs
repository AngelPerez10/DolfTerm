use dolf_render::RectF;

use super::*;
use crate::access::tests::{check, only, tagged, target};
use crate::text_field::{FieldView, TextField};

fn tree(width: f32, count: &str) -> AccessTree {
    let pane = RectF {
        x: 281.0,
        y: 44.0,
        w: width,
        h: 500.0,
    };
    let mut field = TextField::single_line(100);
    field.insert("needle");
    let mut tree = AccessTree::new(pane);
    tree.add_search_bar(
        &SearchBarLayout::compute(pane),
        &SearchBarView {
            field: FieldView {
                field: &field,
                last: None,
                focused: true,
            },
            count,
            found: count == "3 of 27",
            hover: None,
            pressed: None,
        },
    );
    check(&tree);
    tree
}

#[test]
fn the_bar_has_its_text_its_count_and_its_buttons() {
    let t = tree(900.0, "3 of 27");
    let field = only(&t, "find-text");
    assert_eq!(field.name, "Find");
    assert_eq!(field.value.as_ref().unwrap().text, "needle");
    assert_eq!(only(&t, "find-count").name, "3 of 27");
    let next = only(&t, "find-next");
    assert_eq!(
        (next.name.as_str(), next.help, next.enabled),
        ("Next match", "Enter", true)
    );
    let hit = AccessTarget::Search(SearchHit::Next);
    assert_eq!(target(&t, next), Some(hit));
}

#[test]
fn without_matches_there_is_nowhere_to_go() {
    let t = tree(900.0, "No results");
    assert_eq!(only(&t, "find-count").name, "No results");
    assert!(!only(&t, "find-next").enabled && !only(&t, "find-previous").enabled);
    assert!(only(&t, "find-close").enabled);
}

#[test]
fn a_narrow_pane_still_says_the_count() {
    let t = tree(120.0, "3 of 27");
    assert!(only(&t, "find-count").rect.is_empty(), "it is not drawn");
    assert_eq!(tagged(&tree(0.0, ""), "find-count").len(), 0);
}
