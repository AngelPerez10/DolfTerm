use super::*;
use crate::chrome::recorder::{Op, RecordingCanvas};
use crate::chrome::theme::{ADDED_LINES, CHANGED_FILES, LABEL, REMOVED_LINES};
use dolf_render::Color;

const X: f32 = 281.0;
const Y: f32 = 44.0;

/// The space of a header `w` wide.
pub(super) fn wide(w: f32) -> RectF {
    RectF {
        x: X,
        y: Y,
        w,
        h: 32.0,
    }
}

/// The header, `w` wide, of a pane with the focus in a tab of several.
pub(super) fn header(w: f32) -> PaneHeader {
    PaneHeader {
        pane: PaneId(1),
        rect: wide(w),
        logo: LogoId::Terminal,
        name: "powershell".to_owned(),
        project: ProjectView {
            folder: r"~\dev\DolfTerm".to_owned(),
            language: Some(LogoId::Rust),
            branch: Some("main".to_owned()),
            changes: Some(ChangesView {
                files: 3,
                lines: Some((42, 7)),
            }),
        },
        focused: true,
        mode: HeaderMode::Split,
        right: None,
        down: None,
        hover: None,
    }
}

fn drawn(h: &PaneHeader) -> RecordingCanvas {
    let mut c = RecordingCanvas::new(1.0);
    draw_pane_header(&mut c, h);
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

fn said(h: &PaneHeader) -> Vec<String> {
    texts(&drawn(h)).into_iter().map(|(s, ..)| s).collect()
}

fn has_logo(c: &RecordingCanvas, logo: LogoId) -> bool {
    let is = |op: &Op| matches!(op, Op::Logo { id, .. } if *id == logo);
    c.ops.iter().any(is)
}

/// The strokes of the icons, which only the buttons have besides the mark of the branch.
fn strokes(c: &RecordingCanvas, color: Color) -> usize {
    let of = |op: &&Op| matches!(op, Op::Line { width, c, .. } if (*width - 1.2).abs() < 0.01 && *c == color);
    c.ops.iter().filter(of).count()
}

#[test]
fn everything_shows_when_there_is_room() {
    let c = drawn(&header(900.0));
    let said: Vec<_> = texts(&c).into_iter().map(|(s, c, ..)| (s, c)).collect();
    let expected = [
        ("powershell", TEXT),
        (r"~\dev\DolfTerm", TEXT_SECONDARY),
        ("main", LABEL),
        ("±3", CHANGED_FILES),
        ("+42", ADDED_LINES),
        ("−7", REMOVED_LINES),
    ];
    assert_eq!(said, expected.map(|(s, c)| (s.to_owned(), c)));
    assert!(has_logo(&c, LogoId::Terminal) && has_logo(&c, LogoId::Rust));
}

#[test]
fn it_says_only_what_is_known() {
    let numbers = |changes| {
        let mut h = header(900.0);
        h.project.changes = changes;
        said(&h).split_off(3)
    };
    let changes = |files, lines| Some(ChangesView { files, lines });
    assert_eq!(numbers(None).len(), 0);
    // Nothing changed.
    assert_eq!(numbers(changes(0, Some((0, 0)))).len(), 0);
    // A binary file has no lines.
    assert_eq!(numbers(changes(1, Some((0, 0)))), ["±1"]);
    assert_eq!(numbers(changes(2, Some((0, 9)))), ["±2", "−9"]);
    // There may be more, also when none was found.
    assert_eq!(numbers(changes(1000, None)), ["±1000…"]);
    assert_eq!(numbers(changes(0, None)), ["±…"]);
    // Out of a repository, and before the shell started.
    let mut h = header(900.0);
    h.project = ProjectView {
        folder: r"C:\Windows".to_owned(),
        ..ProjectView::default()
    };
    assert_eq!(said(&h), ["powershell", r"C:\Windows"]);
    h.name.clear();
    h.project.folder.clear();
    assert_eq!(said(&h), [] as [String; 0]);
}

#[test]
fn what_does_not_fit_goes_in_order() {
    let mut seen: Vec<(Vec<String>, bool)> = Vec::new();
    for w in (0..900_u16).rev() {
        let h = header(f32::from(w));
        let c = drawn(&h);
        let now = (said(&h), has_logo(&c, LogoId::Rust));
        if seen.last() != Some(&now) {
            seen.push(now);
        }
    }
    let short = ["powershell", "DolfTerm", "main", "±3", "+42", "−7"];
    let expected: [(&[&str], bool); 7] = [
        (
            &["powershell", r"~\dev\DolfTerm", "main", "±3", "+42", "−7"],
            true,
        ),
        (&short, true),
        (&short[..3], true),
        (&short[..3], false),
        (&short[..2], false),
        (&short[..1], false),
        (&[], false),
    ];
    let seen: Vec<_> = seen.iter().map(|(s, logo)| (s.as_slice(), *logo)).collect();
    assert_eq!(seen.len(), expected.len(), "{seen:?}");
    for (seen, expected) in seen.iter().zip(expected) {
        assert!(seen.0 == expected.0 && seen.1 == expected.1, "{seen:?}");
    }
}

#[test]
fn nothing_overlaps_at_any_width() {
    let mut long = header(0.0);
    long.name = "a-shell-with-a-name-that-nobody-would-give-it".to_owned();
    long.project.folder =
        r"C:\Users\someone\source\repos\a-project-with-a-very-long-name\crates\a-crate-too"
            .to_owned();
    long.project.branch =
        Some("feature/a-branch-with-a-very-long-name-that-does-not-fit".to_owned());
    long.project.changes = Some(ChangesView {
        files: 999,
        lines: Some((123_456, 98_765)),
    });
    for h in [header(0.0), long] {
        let mut shown = 0;
        for w in 0..1200_u16 {
            let rect = wide(f32::from(w));
            let h = PaneHeader { rect, ..h.clone() };
            let texts = texts(&drawn(&h));
            let first = header_button(rect, h.mode, HeaderButton::SplitRight);
            let end = first.map_or(rect.x + rect.w, |r| r.x);
            for (s, _, from, to) in &texts {
                assert!(*from >= X + LEFT_PAD && *to <= end, "{w}: {s}");
            }
            for pair in texts.windows(2) {
                assert!(pair[0].3 <= pair[1].2, "{w}: {pair:?}");
            }
            // With more room, nothing goes away.
            assert!(texts.len() >= shown, "{w}");
            shown = texts.len();
        }
        assert_eq!(shown, 6);
    }
}

#[test]
fn the_folder_is_cut_to_its_last_name() {
    assert_eq!(last_name(r"~\dev\DolfTerm"), "DolfTerm");
    assert_eq!(last_name(r"C:\dev\"), "dev");
    assert_eq!(last_name(r"\\server\share"), "share");
    for whole in ["~", r"C:\", "", "one"] {
        assert_eq!(last_name(whole), whole);
    }
}

#[test]
fn a_folder_with_thousands_of_names_is_measured_a_few_times() {
    // As long as what a shell may say (S30), and this runs on every frame.
    let mut h = header(400.0);
    h.project.folder = format!("C:{}", r"\a".repeat(2047));
    let c = drawn(&h);
    assert!(c.has_text("a"));
    // Each thing once, and once more to draw it.
    assert!(c.measured <= 14, "{} times", c.measured);
}

#[test]
fn only_the_focused_pane_shows_its_buttons() {
    let focused = header(600.0);
    let c = drawn(&focused);
    assert_eq!(c.fills().next(), Some((focused.rect, TAB_ACTIVE)));
    assert_eq!(strokes(&c, ICON), 1 + 1 + 6 + 2);

    let mut other = PaneHeader {
        focused: false,
        ..focused
    };
    let c = drawn(&other);
    assert_eq!(c.fills().next(), Some((other.rect, SURFACE_1)));
    assert_eq!(texts(&c)[0].1, SESSION_META);
    assert_eq!(strokes(&c, ICON), 0);
    // Under the pointer they come, and the texts stay where they were.
    let before = texts(&c);
    other.hover = Some(HeaderPart::Free);
    let c = drawn(&other);
    assert_eq!(strokes(&c, ICON), 1 + 1 + 6 + 2);
    assert_eq!(texts(&c), before);
}

/// Six dots where the logo was, if the pane has another place to go.
#[test]
fn the_free_part_of_a_header_has_a_grip() {
    let grip = |mode, hover| {
        let c = drawn(&PaneHeader {
            mode,
            hover,
            ..header(600.0)
        });
        let dots = c.fills().filter(|(r, _)| r.w < 3.0).count();
        (dots, has_logo(&c, LogoId::Terminal))
    };
    let close = HeaderPart::Button(HeaderButton::Close);
    assert_eq!(grip(HeaderMode::Split, Some(HeaderPart::Free)), (6, false));
    assert_eq!(grip(HeaderMode::Split, Some(close)), (0, true));
    assert_eq!(grip(HeaderMode::Split, None), (0, true));
    for mode in [HeaderMode::Single, HeaderMode::Maximized] {
        assert_eq!(grip(mode, Some(HeaderPart::Free)), (0, true));
    }
}

#[test]
fn the_buttons_are_those_that_do_something() {
    use HeaderButton::{Close, Maximize, SplitDown, SplitRight};
    let there = |mode| {
        let all = [SplitRight, SplitDown, Maximize, Close];
        let there = all.map(|b| header_button(wide(600.0), mode, b).is_some());
        all.into_iter()
            .zip(there)
            .filter(|(_, t)| *t)
            .map(|(b, _)| b)
            .collect::<Vec<_>>()
    };
    assert_eq!(there(HeaderMode::Single), [SplitRight, SplitDown]);
    assert_eq!(
        there(HeaderMode::Split),
        [SplitRight, SplitDown, Maximize, Close]
    );
    assert_eq!(there(HeaderMode::Maximized), [Maximize, Close]);
    // The narrowest pane: 20 cells of 8 DIP and their padding.
    let first = header_button(wide(180.0), HeaderMode::Split, SplitRight);
    assert!(first.is_some_and(|r| r.x > X + LEFT_PAD + LOGO));
}

#[test]
fn the_hit_is_where_the_button_is_drawn() {
    let rect = wide(600.0);
    for mode in [HeaderMode::Single, HeaderMode::Split, HeaderMode::Maximized] {
        for &button in mode.buttons() {
            let r = header_button(rect, mode, button).unwrap();
            assert!(r.y >= rect.y && r.y + r.h <= rect.y + rect.h - 1.0);
            assert!(r.x + r.w <= rect.x + rect.w);
            let center = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            let hit = Some(HeaderPart::Button(button));
            assert_eq!(header_hit(rect, mode, center), hit);
        }
        // The logo and the texts.
        assert_eq!(
            header_hit(rect, mode, (X + 20.0, Y + 16.0)),
            Some(HeaderPart::Free)
        );
        assert_eq!(header_hit(rect, mode, (X + 20.0, Y + 32.0)), None);
    }
}

/// A window made so small that a pane has no room for its header.
#[test]
fn a_header_that_is_cut_has_nothing_in_it() {
    for (w, h) in [(0.0, 0.0), (600.0, 0.0), (600.0, 20.0), (10.0, 32.0)] {
        let rect = RectF { w, h, ..wide(0.0) };
        let h = PaneHeader {
            rect,
            ..header(0.0)
        };
        assert!(header_button(rect, h.mode, HeaderButton::Close).is_none());
        assert!(texts(&drawn(&h)).is_empty(), "{rect:?}");
    }
}

#[test]
fn a_button_that_can_not_split_says_why() {
    let button = HeaderButton::SplitRight;
    let mut h = header(600.0);
    assert_eq!(h.button_name(button), ("Split right", Some("Alt+Shift++")));
    h.hover = Some(HeaderPart::Button(button));
    assert_eq!(drawn(&h).fills().count(), 2, "lit under the pointer");
    for (why, says) in [
        (NoSplit::NoRoom, "No room"),
        (NoSplit::PaneLimit, "8 panes at most"),
    ] {
        h.right = Some(why);
        assert!(!h.enabled(button) && h.enabled(HeaderButton::SplitDown));
        assert_eq!(h.button_name(button), ("Split right", Some(says)));
        let c = drawn(&h);
        assert_eq!(strokes(&c, DISABLED), 1);
        assert_eq!(c.fills().count(), 1, "it does not answer to the pointer");
    }
}

/// The shortcuts act on the pane with the focus, whatever is under the pointer.
#[test]
fn the_shortcut_is_of_the_focused_pane() {
    let mut h = header(600.0);
    let close = HeaderButton::Close;
    assert_eq!(h.button_name(close), ("Close pane", Some("Ctrl+Shift+W")));
    let maximize = HeaderButton::Maximize;
    assert_eq!(
        h.button_name(maximize),
        ("Maximize", Some("Alt+Shift+Enter"))
    );
    h.mode = HeaderMode::Maximized;
    assert_eq!(h.button_name(maximize).0, "Restore");
    h.focused = false;
    assert_eq!(h.button_name(close), ("Close pane", None));
}

#[test]
fn it_never_says_the_folder_nor_the_branch_in_a_log() {
    let said = format!("{:?} {:?}", header(600.0), header(600.0).project);
    assert!(!said.contains("dev") && !said.contains("main"), "{said}");
}
