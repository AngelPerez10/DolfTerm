use super::*;
use crate::chrome::recorder::{Op, RecordingCanvas};

fn view() -> ProjectView {
    ProjectView {
        folder: r"~\dev\DolfTerm".to_owned(),
        language: Some(LogoId::Rust),
        branch: Some("main".to_owned()),
        changes: Some(ChangesView {
            files: 3,
            lines: Some((42, 7)),
        }),
    }
}

fn bar(w: f32) -> RectF {
    RectF {
        x: 281.0,
        y: 44.0,
        w,
        h: 33.0,
    }
}

fn drawn(view: &ProjectView, w: f32) -> RecordingCanvas {
    let mut c = RecordingCanvas::new(1.0);
    draw_project_bar(&mut c, bar(w), view);
    c
}

/// Every text with its colour and the span it covers.
fn texts(c: &RecordingCanvas) -> Vec<(String, Color, f32, f32)> {
    c.ops
        .iter()
        .filter_map(|op| match op {
            Op::Text { s, c, r, drawn, .. } => Some((s.clone(), *c, r.x, r.x + drawn)),
            _ => None,
        })
        .collect()
}

#[test]
fn it_says_the_folder_the_branch_and_the_changes() {
    let c = drawn(&view(), 900.0);
    let said: Vec<_> = texts(&c).into_iter().map(|(s, c, ..)| (s, c)).collect();
    let expected = [
        (r"~\dev\DolfTerm", TEXT),
        ("main", crate::chrome::theme::LABEL),
        ("±3", CHANGED_FILES),
        ("+42", ADDED_LINES),
        ("−7", REMOVED_LINES),
    ];
    assert_eq!(said, expected.map(|(s, c)| (s.to_owned(), c)));
    let logo = |op: &Op| {
        matches!(
            op,
            Op::Logo {
                id: LogoId::Rust,
                ..
            }
        )
    };
    assert!(c.ops.iter().any(logo));
}

#[test]
fn it_says_only_what_is_known() {
    let said = |changes| {
        let view = ProjectView { changes, ..view() };
        let c = drawn(&view, 900.0);
        let texts = texts(&c).into_iter().map(|(s, ..)| s);
        texts.skip(2).collect::<Vec<_>>()
    };
    let changes = |files, lines| Some(ChangesView { files, lines });
    assert_eq!(said(None).len(), 0);
    // Nothing changed.
    assert_eq!(said(changes(0, Some((0, 0)))).len(), 0);
    // A binary file has no lines.
    assert_eq!(said(changes(1, Some((0, 0)))), ["±1"]);
    assert_eq!(said(changes(2, Some((0, 9)))), ["±2", "−9"]);
    // There may be more, also when none was found.
    assert_eq!(said(changes(1000, None)), ["±1000…"]);
    assert_eq!(said(changes(0, None)), ["±…"]);
    // Out of a repository.
    let plain = ProjectView {
        folder: r"C:\Windows".to_owned(),
        ..ProjectView::default()
    };
    let c = drawn(&plain, 900.0);
    assert_eq!(texts(&c).len(), 1);
    assert!(!c.ops.iter().any(|op| matches!(op, Op::Logo { .. })));
}

#[test]
fn nothing_overlaps_nor_leaves_the_bar_at_any_width() {
    let long = ProjectView {
        folder: r"C:\Users\someone\source\repos\a-project-with-a-long-name\crates\app".to_owned(),
        branch: Some("feature/a-branch-with-a-very-long-name-that-does-not-fit".to_owned()),
        changes: Some(ChangesView {
            files: 999,
            lines: Some((123_456, 98_765)),
        }),
        ..view()
    };
    for view in [view(), long] {
        let mut shown = 0;
        for w in 0..1200_u16 {
            let w = f32::from(w);
            let texts = texts(&drawn(&view, w));
            let end = bar(w).x + w;
            for (s, _, from, to) in &texts {
                assert!(*from >= 281.0 && *to <= end.max(*from), "{w}: {s}");
            }
            for pair in texts.windows(2) {
                assert!(pair[0].3 <= pair[1].2, "{w}: {pair:?}");
            }
            // With more room, nothing goes away.
            assert!(texts.len() >= shown, "{w}");
            shown = texts.len();
        }
        assert_eq!(shown, 5);
    }
}

#[test]
fn the_changes_go_first_and_the_folder_stays() {
    // The narrowest pane: the smallest window with the sidebar.
    assert_eq!(texts(&drawn(&view(), 359.0)).len(), 5);
    let counts: Vec<usize> = [190.0, 180.0, 100.0]
        .map(|w| texts(&drawn(&view(), w)).len())
        .to_vec();
    assert_eq!(counts, [2, 2, 1]);
}

#[test]
fn a_long_folder_keeps_its_last_names() {
    let mut c = RecordingCanvas::new(1.0);
    let mut fit = |folder: &str, w: f32| fit_folder(&mut c, folder, w);
    // Every character takes 7 DIP.
    let folder = r"~\dev\DolfTerm\crates";
    assert_eq!(fit(folder, 147.0), folder);
    assert_eq!(fit(folder, 146.0), r"…\DolfTerm\crates");
    assert_eq!(fit(folder, 100.0), r"…\crates");
    // The canvas cuts the last one.
    assert_eq!(fit(folder, 30.0), "crates");
    assert_eq!(fit(r"C:\", 10.0), r"C:\");
    assert_eq!(fit("", 0.0), "");
}

#[test]
fn a_folder_with_thousands_of_names_is_measured_a_few_times() {
    // As long as what a shell may say (S30).
    let folder = format!("C:{}", r"\a".repeat(2047));
    let mut c = RecordingCanvas::new(1.0);
    assert_eq!(
        fit_folder(&mut c, &folder, 70.0),
        format!("…{}", r"\a".repeat(4))
    );
    assert!(c.measured <= 13, "{} times", c.measured);
    assert_eq!(fit_folder(&mut c, &folder, 1.0), "a");
}

#[test]
fn the_changes_never_show_without_the_branch() {
    // They are narrower than it.
    let view = ProjectView {
        changes: Some(ChangesView {
            files: 1,
            lines: Some((0, 0)),
        }),
        ..view()
    };
    for w in 0..400_u16 {
        let texts = texts(&drawn(&view, f32::from(w)));
        let shows = |text: &str| texts.iter().any(|(s, ..)| s == text);
        assert!(shows("main") || !shows("±1"), "{w}: {texts:?}");
    }
}

#[test]
fn it_never_says_the_folder_nor_the_branch_in_a_log() {
    let said = format!("{:?}", view());
    assert!(!said.contains("dev") && !said.contains("main"), "{said}");
}
