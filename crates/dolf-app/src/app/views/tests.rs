use std::path::Path;
use std::path::PathBuf;

use dolf_render::RectF;
use dolf_term::GridSize;
use dolf_ui::Menu;
use dolf_ui::views::usage::Range;
use dolf_ui::views::usage::UsageData;
use dolf_ui::views::usage::UsageHit;
use dolf_ui::views::usage::UsageLayout;
use dolf_ui::views::usage::UsageSource;
use dolf_ui::views::usage::view_summary;
use dolf_window::KeyInput;
use dolf_window::WheelLines;

use super::super::tabs::{TabContent, Tabs};
use super::keys::{Escape, VK_ESCAPE, VK_RETURN, ViewHeld, ViewKey, view_escape_of, view_key};
use super::new_session::{NewSessionState, ViewAction, initial_folder, is_drive_path};
use super::usage::{UsageAction, UsageState, sample_usage, usage_tab};
use super::*;

fn grid() -> GridSize {
    GridSize::new(80, 24)
}

fn empty_usage() -> UsageState {
    UsageState::new(UsageData::default(), UsageSource::Reading)
}

#[test]
fn new_session_folder_falls_back_without_a_terminal_tab() {
    let mut tabs = Tabs::default();
    let view = tabs
        .new_view(TabContent::NewSession(NewSessionState::new(PathBuf::new())))
        .unwrap();
    let home = PathBuf::from(r"C:\Users\someone");
    // No terminal tab: the configured folder, else the profile.
    assert_eq!(
        initial_folder(&tabs, Some(view), || Some(home.clone())),
        home
    );
    assert_eq!(initial_folder(&tabs, None, || None), PathBuf::new());
    // The last active terminal's folder wins.
    let term = tabs.new_tab(grid()).unwrap();
    let dir = PathBuf::from(r"C:\dev\project");
    tabs.by_id(term)
        .and_then(|t| t.focused_pane_mut())
        .unwrap()
        .cwd = Some(dir.clone());
    assert_eq!(
        initial_folder(&tabs, Some(term), || Some(home.clone())),
        dir
    );
    // A closed one falls back again.
    let _ = tabs.close(term);
    assert_eq!(
        initial_folder(&tabs, Some(term), || Some(home.clone())),
        home
    );
}

#[test]
fn picked_folder_is_validated() {
    let start = PathBuf::from(r"C:\dev");
    let mut s = NewSessionState::new(start.clone());
    let long = PathBuf::from(format!(r"C:\{}", "a".repeat(5000)));
    for bad in [
        PathBuf::from("relativa"),
        PathBuf::from("C:\\a\u{202e}b"),
        PathBuf::from("C:\\a\u{7}b"),
        long,
        PathBuf::from(r"\\server\share\dir"),
        PathBuf::from(r"\\?\GLOBALROOT\Device\x"),
    ] {
        assert!(!s.set_folder(Some(bad.clone())), "{}", bad.display());
        assert_eq!(s.folder, start, "{}", bad.display());
    }
    assert!(!s.set_folder(None), "a cancelled picker changes nothing");
    assert_eq!(s.folder, start);
    let generation = s.branch_gen;
    assert!(s.set_folder(Some(PathBuf::from(r"D:\work"))));
    assert_eq!(s.folder, Path::new(r"D:\work"));
    assert_ne!(s.branch_gen, generation, "the branch is read again");
    assert_eq!(s.branch, None);
}

fn key(vk: u16, repeat: bool, ctrl: bool) -> KeyInput {
    KeyInput {
        vk,
        scan: 0,
        mods: dolf_window::KeyMods {
            ctrl,
            ..dolf_window::KeyMods::default()
        },
        repeat,
        base_char: None,
        extended: false,
        control: 0,
        unicode: None,
    }
}

#[test]
fn escape_back_to_a_terminal_swallows_its_char() {
    use super::super::input::{Encoded, KeyTarget, KeyboardEvent, TextGate};
    for win32 in [false, true] {
        let mut tabs = Tabs::default();
        let _ = tabs.new_tab(grid());
        let view = tabs
            .new_view(TabContent::NewSession(NewSessionState::new(PathBuf::new())))
            .unwrap();
        assert!(tabs.activate(1));
        // Esc went down in the view and closes it: its neighbour, the terminal, becomes active
        // and gets the keys before the character comes.
        let mut gate = TextGate::default();
        gate.key_down(&key(VK_ESCAPE, false, false), Some(KeyTarget::View(view)));
        let _ = tabs.close(view);
        let term = tabs.focused_pane_mut().unwrap();
        let pane = Some(KeyTarget::Pane(term.id));
        assert!(!gate.admits('\u{1b}', pane), "win32 = {win32}");
        // The next key is the terminal's, and its character goes through.
        let nothing = if win32 {
            Encoded::Win32(Vec::new())
        } else {
            Encoded::Vt(Vec::new())
        };
        gate.key_down(&key(0x41, false, false), pane);
        assert!(gate.admits('a', pane));
        assert_ne!(
            term.keyboard.translate(win32, KeyboardEvent::Text('a')),
            nothing
        );
    }
}

#[test]
fn held_enter_or_escape_acts_once() {
    assert_eq!(
        view_key(&key(VK_RETURN, false, false)),
        Some(ViewKey::Enter)
    );
    assert_eq!(
        view_key(&key(VK_ESCAPE, false, false)),
        Some(ViewKey::Escape)
    );
    // Auto-repeats (lParam bit 30) do nothing in the view...
    assert_eq!(view_key(&key(VK_RETURN, true, false)), None);
    assert_eq!(view_key(&key(VK_ESCAPE, true, false)), None);
    assert_eq!(view_key(&key(VK_RETURN, false, true)), None, "Ctrl+Enter");
    assert_eq!(view_key(&key(0x41, false, false)), None);
    // ...and, once Enter opened a terminal, are dropped there until Enter is released.
    let mut held = ViewHeld::default();
    held.view_down(VK_RETURN);
    assert!(held.terminal_down(&key(VK_RETURN, true, false)));
    assert!(!held.terminal_down(&key(0x41, true, false)), "another key");
    assert!(held.up(VK_RETURN), "its release is dropped too");
    assert!(!held.terminal_down(&key(VK_RETURN, true, false)));
    // A new press in the terminal is the terminal's own, release included.
    held.view_down(VK_RETURN);
    assert!(!held.terminal_down(&key(VK_RETURN, false, false)));
    assert!(!held.up(VK_RETURN));
}

#[test]
fn modifier_released_after_leaving_a_view_never_reaches_the_shell() {
    const VK_CONTROL: u16 = 0x11;
    const VK_TAB: u16 = 0x09;
    // Ctrl+Tab in a view: Ctrl and Tab go down there, then a terminal is active.
    let mut held = ViewHeld::default();
    held.view_down(VK_CONTROL);
    held.view_down(VK_TAB);
    // Ctrl still held auto-repeats into the terminal: dropped.
    assert!(held.terminal_down(&key(VK_CONTROL, true, true)));
    // Both releases are dropped, whatever their order.
    assert!(held.up(VK_TAB));
    assert!(
        held.up(VK_CONTROL),
        "Ctrl's key-up would reach the shell unmatched"
    );
    // Released once only: the next Ctrl press and release belong to the terminal.
    assert!(!held.terminal_down(&key(VK_CONTROL, false, true)));
    assert!(!held.up(VK_CONTROL));
}

#[test]
fn escape_closes_menu_first_then_tab() {
    let mut s = NewSessionState::new(PathBuf::from(r"C:\dev"));
    s.menu = Some(Menu::Agent);
    assert_eq!(s.on_escape(), Escape::MenuClosed);
    assert_eq!(s.menu, None);
    assert_eq!(s.on_escape(), Escape::CloseTab);
}

#[test]
fn escape_on_the_only_tab_never_closes_it() {
    // Agent usage (no New session state): Esc and the "esc" chip.
    assert_eq!(view_escape_of(None, 1), Escape::Stay);
    assert_eq!(view_escape_of(None, 2), Escape::CloseTab);
    // New session: the open menu still closes first, then nothing happens.
    let mut s = NewSessionState::new(PathBuf::from(r"C:\dev"));
    s.menu = Some(Menu::Agent);
    assert_eq!(view_escape_of(Some(&mut s), 1), Escape::MenuClosed);
    assert_eq!(s.menu, None);
    assert_eq!(view_escape_of(Some(&mut s), 1), Escape::Stay);
    assert_eq!(view_escape_of(Some(&mut s), 3), Escape::CloseTab);
}

#[test]
fn branches_are_read_only_for_drive_letter_folders() {
    assert!(is_drive_path(Path::new(r"C:\dev")));
    assert!(is_drive_path(Path::new(r"\\?\C:\dev")));
    assert!(!is_drive_path(Path::new(r"\\server\share")));
    assert!(!is_drive_path(Path::new(r"\\.\pipe\x")));
    assert!(!is_drive_path(Path::new("relative")));
    assert!(!is_drive_path(Path::new("")));
}

#[test]
fn a_click_acts_on_release_over_the_same_element() {
    use dolf_ui::NewSessionHit as H;
    let mut s = NewSessionState::new(PathBuf::from(r"C:\dev"));
    assert!(s.on_down(Some(H::Folder)));
    assert_eq!(s.on_up(Some(H::Folder)), (true, Some(ViewAction::Folder)));
    s.on_down(Some(H::OpenTerminal));
    assert_eq!(s.on_up(Some(H::Folder)).1, None, "released elsewhere");
    // The disabled selector and the prompt do nothing, and are no hover.
    for hit in [H::Model, H::Prompt] {
        s.on_down(Some(hit));
        assert_eq!(s.on_up(Some(hit)).1, None, "{hit:?}");
        assert!(!s.on_move(Some(hit)), "{hit:?}");
    }
    assert!(s.on_move(Some(H::AgentSelector)));
    assert!(
        !s.on_move(Some(H::AgentSelector)),
        "an unchanged hover draws nothing"
    );
    s.on_down(Some(H::AgentSelector));
    assert_eq!(
        s.on_up(Some(H::AgentSelector)).1,
        Some(ViewAction::ToggleMenu(Menu::Agent))
    );
    s.menu = Some(Menu::Agent);
    s.on_down(Some(H::AgentItem(1)));
    assert_eq!(
        s.on_up(Some(H::AgentItem(1))).1,
        Some(ViewAction::PickAgent(1))
    );
    // A press outside the open menu closes it.
    assert!(s.on_down(None));
    assert_eq!(s.menu, None);
}

#[test]
fn usage_icon_opens_one_tab_and_reactivates_it() {
    let mut tabs = Tabs::default();
    let _ = tabs.new_tab(grid());
    let first = usage_tab(&mut tabs, empty_usage).unwrap();
    assert!(tabs.activate(tabs.index_of(first).unwrap()));
    assert!(tabs.active().and_then(Tab::usage).is_some());
    // Back on the terminal, the icon again: the same tab, no new one.
    assert!(tabs.activate(0));
    let again = usage_tab(&mut tabs, || panic!("a second Agent usage tab")).unwrap();
    assert_eq!(again, first);
    assert!(tabs.activate(tabs.index_of(again).unwrap()));
    assert!(tabs.active().and_then(Tab::usage).is_some());
    let usage_tabs = tabs
        .iter()
        .filter(|t| matches!(t.content, TabContent::Usage(_)))
        .count();
    assert_eq!((tabs.len(), usage_tabs), (2, 1));
}

#[cfg(debug_assertions)]
fn pane() -> RectF {
    RectF {
        x: 281.0,
        y: 44.0,
        w: 999.0,
        h: 756.0,
    }
}

// The fixture exists only in debug builds (S24).
#[cfg(debug_assertions)]
#[test]
fn summary_is_recomputed_only_on_filter_change() {
    let mut u = sample_usage();
    let n = u.summaries;
    // Hover, press, scroll and frames never summarise again.
    assert!(u.on_move(Some(UsageHit::Model(0))));
    assert!(!u.on_move(Some(UsageHit::Model(0))), "unchanged hover");
    let _ = u.on_down(Some(UsageHit::Model(0)));
    let _ = u.on_up(Some(UsageHit::Model(0)));
    assert!(u.on_wheel(-120, WheelLines::Lines(3), pane()));
    for _ in 0..5 {
        let _ = u.layout(pane());
    }
    assert_eq!(u.summaries, n);
    // A range click does.
    let _ = u.on_down(Some(UsageHit::Range(Range::Days30)));
    let (_, action) = u.on_up(Some(UsageHit::Range(Range::Days30)));
    assert_eq!(action, Some(UsageAction::Range(Range::Days30)));
    assert!(u.apply(UsageAction::Range(Range::Days30)));
    assert_eq!((u.summaries, u.view.range), (n + 1, Range::Days30));
    // The same range again changes nothing.
    assert!(!u.apply(UsageAction::Range(Range::Days30)));
    assert_eq!(u.summaries, n + 1);
    // An agent filters; the same agent again clears the filter.
    assert!(u.apply(UsageAction::Agent(1)));
    assert_eq!((u.summaries, u.view.agent), (n + 2, Some(1)));
    assert_eq!(u.summary, view_summary(&u.data, &u.view));
    assert!(u.apply(UsageAction::Agent(1)));
    assert_eq!((u.summaries, u.view.agent), (n + 3, None));
}

// The fixture exists only in debug builds (S24).
#[cfg(debug_assertions)]
#[test]
fn usage_clicks_act_on_release_and_models_only_hover() {
    let mut u = sample_usage();
    for hit in [
        UsageHit::Range(Range::All),
        UsageHit::Agent(0),
        UsageHit::Esc,
    ] {
        assert!(u.on_down(Some(hit)), "{hit:?}");
        assert!(u.on_up(Some(hit)).1.is_some(), "{hit:?}");
    }
    let _ = u.on_down(Some(UsageHit::Agent(0)));
    assert_eq!(
        u.on_up(Some(UsageHit::Agent(1))).1,
        None,
        "released elsewhere"
    );
    let _ = u.on_down(Some(UsageHit::Esc));
    assert_eq!(u.on_up(Some(UsageHit::Esc)).1, Some(UsageAction::Close));
    // A model row shows its tooltip on hover but is no button.
    assert!(!u.on_down(Some(UsageHit::Model(0))));
    assert_eq!(u.on_up(Some(UsageHit::Model(0))).1, None);
    // An agent index outside the data filters nothing.
    assert!(!u.apply(UsageAction::Agent(99)));
}

// The fixture exists only in debug builds (S24).
#[cfg(debug_assertions)]
#[test]
fn usage_wheel_scrolls_lines_of_20_dip_and_keeps_partial_deltas() {
    let mut u = sample_usage();
    assert!(u.on_wheel(-120, WheelLines::Lines(3), pane()));
    assert!((u.view.scroll - 60.0).abs() < 1e-3, "{}", u.view.scroll);
    // A high-resolution wheel: three thirds of a notch are one notch.
    for _ in 0..3 {
        let _ = u.on_wheel(-40, WheelLines::Lines(3), pane());
    }
    assert!((u.view.scroll - 120.0).abs() < 1e-3, "{}", u.view.scroll);
    // Up past the top stops at 0; wheel scrolling turned off does nothing.
    assert!(u.on_wheel(1200, WheelLines::Lines(3), pane()));
    assert!(u.view.scroll.abs() < 1e-3);
    assert!(!u.on_wheel(1200, WheelLines::Lines(3), pane()));
    assert!(!u.on_wheel(-120, WheelLines::Lines(0), pane()));
    // A page per notch, and never past the end of the content.
    let short = RectF { h: 300.0, ..pane() };
    assert!(u.on_wheel(-120, WheelLines::Page, short));
    assert!((u.view.scroll - 300.0).abs() < 1e-3, "{}", u.view.scroll);
    let _ = u.on_wheel(-120 * 100, WheelLines::Page, pane());
    let end = UsageLayout::compute(pane(), &u.summary, &u.view).content_h - pane().h;
    assert!(
        (u.view.scroll - end).abs() < 1e-3,
        "{} vs {end}",
        u.view.scroll
    );
    // A taller pane (a resize) clamps the scroll again.
    let tall = RectF {
        h: 5000.0,
        ..pane()
    };
    let _ = u.layout(tall);
    assert!(u.view.scroll.abs() < 1e-3);
}

#[cfg(debug_assertions)]
#[test]
fn new_data_keeps_the_range_the_filter_and_the_scroll() {
    let mut u = empty_usage();
    assert!(u.apply(UsageAction::Range(Range::Days90)));
    let read = |at: &str| UsageSource::Read(at.to_owned());
    u.set_data(dolf_ui::views::usage::fixture(), read("10:00"));
    assert!(!u.view.empty);
    assert_eq!(u.view.range, Range::Days90);
    assert!(u.summary.input.value > 0);
    assert!(u.apply(UsageAction::Agent(1)));
    u.view.scroll = 40.0;
    let _ = u.on_move(Some(UsageHit::Model(0)));
    u.set_data(dolf_ui::views::usage::fixture(), read("10:05"));
    assert_eq!((u.view.agent, u.view.hover), (Some(1), None));
    assert!((u.view.scroll - 40.0).abs() < f32::EPSILON);
    assert_eq!(u.view.source, read("10:05"));
    // A reading that failed does not take away what is shown.
    u.set_data(UsageData::default(), UsageSource::Failed);
    assert_eq!((u.view.empty, &u.view.source), (false, &read("10:05")));
    let mut first = empty_usage();
    first.set_data(UsageData::default(), UsageSource::Failed);
    assert_eq!(first.view.source, UsageSource::Failed);
}

#[test]
fn usage_starts_empty_without_data() {
    let u = empty_usage();
    assert!(u.view.empty);
    assert_eq!(u.view.source, UsageSource::Reading);
    assert_eq!(u.view.range, Range::Days7);
    #[cfg(debug_assertions)]
    assert!(!sample_usage().view.empty);
}
