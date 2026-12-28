use dolf_render::LogoId;
use dolf_window::RectPx;

use super::super::theme::{CAPTION_BTN_W, TAB_MIN_W};
use super::super::{ChromeState, TabKind, TabView};
use super::*;

const CLIENT: (f32, f32) = (1280.0, 800.0);

fn state(n: usize, active: usize, sidebar_open: bool) -> ChromeState {
    ChromeState {
        tabs: (0..n)
            .map(|i| TabView {
                title: format!("tab {i}"),
                logo: LogoId::Terminal,
                bell: false,
                kind: TabKind::Terminal,
            })
            .collect(),
        active,
        sidebar_open,
        focused: true,
        ..ChromeState::default()
    }
}

fn center(r: RectF) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn layout_with_sidebar_places_pane_right_of_it() {
    let l = ChromeLayout::compute(CLIENT, 1, true);
    assert_eq!(
        l.pane,
        RectF {
            x: 281.0,
            y: 44.0,
            w: 999.0,
            h: 756.0
        }
    );
    assert_eq!(
        l.sidebar,
        Some(RectF {
            x: 0.0,
            y: 44.0,
            w: 280.0,
            h: 756.0
        })
    );
    assert!(near(l.tabs[0].x, 281.0));
}

#[test]
fn layout_without_sidebar_uses_full_width() {
    let l = ChromeLayout::compute(CLIENT, 1, false);
    assert_eq!(l.sidebar, None);
    assert_eq!(
        l.pane,
        RectF {
            x: 0.0,
            y: 44.0,
            w: 1280.0,
            h: 756.0
        }
    );
    assert!(near(l.tabs[0].x, 52.0));
}

#[test]
fn tabs_shrink_then_hide_but_keep_active_visible() {
    for open in [true, false] {
        let l = ChromeLayout::compute(CLIENT, 3, open);
        assert_eq!(l.tabs.len(), 3);
        assert!(l.tabs.iter().all(|t| near(t.w, 200.0)), "{:?}", l.tabs);

        let l = ChromeLayout::compute(CLIENT, 12, open);
        assert_ne!(l.tabs.len(), 0);
        assert!(l.tabs.iter().all(|t| t.w >= TAB_MIN_W));

        let l = ChromeLayout::compute(CLIENT, 40, open);
        assert!(l.tabs.len() < 40);
        assert!(l.tabs.iter().all(|t| t.w >= TAB_MIN_W));
        let shown: Vec<usize> = (0..l.tabs.len()).map(|s| l.tab_in_slot(s, 39)).collect();
        assert!(shown.contains(&39), "{shown:?}");
        // The active tab takes the last slot; the others keep their order.
        assert_eq!(shown.last(), Some(&39));
        assert_eq!(shown[0], 0);
        // An active tab that fits stays in its own slot.
        assert_eq!(l.tab_in_slot(0, 0), 0);

        // Nothing overlaps the new-tab button, which stays left of the right icons.
        let last = l.tabs[l.tabs.len() - 1];
        assert!(last.x + last.w < l.new_tab.x);
        assert!(l.new_tab.x + l.new_tab.w <= l.right_icons[0].x);
    }
}

#[test]
fn caption_buttons_are_right_aligned() {
    let l = ChromeLayout::compute(CLIENT, 1, true);
    assert!(near(l.caption[2].x + CAPTION_BTN_W, l.client.w));
    assert!(near(l.caption[1].x + CAPTION_BTN_W, l.caption[2].x));
    assert!(near(l.caption[0].x + CAPTION_BTN_W, l.caption[1].x));
    assert!(l.caption.iter().all(|r| near(r.h, 44.0) && near(r.y, 0.0)));
    assert!(l.right_icons[2].x + l.right_icons[2].w < l.caption[0].x);
}

#[test]
fn hit_maps_every_element() {
    let l = ChromeLayout::compute(CLIENT, 3, true);
    let s = state(3, 1, true);
    let cases = [
        (l.sidebar_toggle, ChromeHit::SidebarToggle),
        (l.tabs[0], ChromeHit::Tab(0)),
        (l.tabs[2], ChromeHit::Tab(2)),
        (l.tab_close[1], ChromeHit::TabClose(1)),
        (l.new_tab, ChromeHit::NewTab),
        (l.right_icons[0], ChromeHit::Usage),
        (l.right_icons[1], ChromeHit::Activity),
        (l.right_icons[2], ChromeHit::Globe),
        (l.caption[0], ChromeHit::Caption(CaptionButton::Minimize)),
        (l.caption[1], ChromeHit::Caption(CaptionButton::Maximize)),
        (l.caption[2], ChromeHit::Caption(CaptionButton::Close)),
    ];
    for (r, want) in cases {
        assert_eq!(l.hit(&s, center(r)), Some(want), "{r:?}");
    }
    assert_eq!(l.hit(&s, center(l.pane)), None);
    // The "DolfTerm" label and the space after the tabs drag the window.
    assert_eq!(l.hit(&s, (100.0, 22.0)), None);
    assert_eq!(l.hit(&s, (l.new_tab.x + l.new_tab.w + 2.0, 22.0)), None);
}

#[test]
fn tab_close_only_on_active_or_hovered() {
    let l = ChromeLayout::compute(CLIENT, 3, true);
    let mut s = state(3, 0, true);
    assert_eq!(l.hit(&s, center(l.tab_close[1])), Some(ChromeHit::Tab(1)));
    assert_eq!(
        l.hit(&s, center(l.tab_close[0])),
        Some(ChromeHit::TabClose(0))
    );
    s.hover = Some(ChromeHit::Tab(1));
    assert_eq!(
        l.hit(&s, center(l.tab_close[1])),
        Some(ChromeHit::TabClose(1))
    );
    s.hover = Some(ChromeHit::TabClose(2));
    assert_eq!(
        l.hit(&s, center(l.tab_close[2])),
        Some(ChromeHit::TabClose(2))
    );
}

#[test]
fn overflowing_active_tab_hits_through_the_last_slot() {
    let l = ChromeLayout::compute(CLIENT, 40, true);
    let s = state(40, 39, true);
    let last = l.tabs.len() - 1;
    assert_eq!(l.hit(&s, center(l.tabs[last])), Some(ChromeHit::Tab(39)));
    assert_eq!(
        l.hit(&s, center(l.tab_close[last])),
        Some(ChromeHit::TabClose(39))
    );
    assert_eq!(l.slot_of(39, 39), Some(last));
    assert_eq!(l.slot_of(last, 39), None);
    assert_eq!(l.slot_of(0, 39), Some(0));
}

#[test]
#[allow(clippy::cast_possible_truncation)]
fn regions_mark_tabs_interactive_and_free_caption_not() {
    let l = ChromeLayout::compute(CLIENT, 3, true);
    let r = l.regions(1.0);
    let inside = |p: (i32, i32)| r.interactive.iter().any(|rect| rect.contains(p));
    for t in &l.tabs {
        // Each slot covers its separator too.
        let px = RectPx {
            x: t.x as i32,
            y: t.y as i32,
            w: t.w as i32 + 1,
            h: t.h as i32,
        };
        assert!(r.interactive.contains(&px), "{px:?} in {:?}", r.interactive);
    }
    assert!(inside((
        (l.new_tab.x + 1.0) as i32,
        (l.new_tab.y + 1.0) as i32
    )));
    // Between the globe and the minimise button: free caption.
    let gap = (l.caption[0].x - 4.0) as i32;
    assert!(!inside((gap, 22)));
    assert!(!r.minimize.contains((gap, 22)));
    // The whole sidebar is interactive; the terminal is the text area, under the project bar.
    assert!(inside((10, 700)));
    assert_eq!(
        r.text_area,
        Some(RectPx {
            x: 281,
            y: 77,
            w: 999,
            h: 723
        })
    );
    assert_eq!(
        r.close,
        RectPx {
            x: 1234,
            y: 0,
            w: 46,
            h: 44
        }
    );
    assert_eq!(r.caption_h, 44);
}

#[test]
fn separators_belong_to_the_tab_on_their_left() {
    let l = ChromeLayout::compute(CLIENT, 3, true);
    let s = state(3, 0, true);
    for i in 0..3 {
        let sep = (l.tabs[i].x + l.tabs[i].w + 0.5, 22.0);
        assert_eq!(l.hit(&s, sep), Some(ChromeHit::Tab(i)));
    }
    // No pixel between two tabs drags the window, at any scale.
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let l = ChromeLayout::compute((1280.0 / scale, 800.0 / scale), 5, true);
        let r = l.regions(scale);
        let first = r.interactive[0];
        let last = r.interactive[l.tabs.len() - 1];
        for x in first.x..last.x + last.w {
            assert!(
                r.interactive.iter().any(|rect| rect.contains((x, 10))),
                "gap at x {x}, scale {scale}"
            );
        }
    }
}

#[test]
fn stale_active_never_yields_a_missing_tab() {
    // The active index is past the tabs (stale state): every slot shows its own tab.
    let l = ChromeLayout::compute(CLIENT, 40, true);
    let last = l.tabs.len() - 1;
    assert_eq!(l.tab_in_slot(last, 50), last);
    assert_eq!(l.tab_in_slot(last, 39), 39);
    let s = state(40, 50, true);
    assert_eq!(l.hit(&s, center(l.tabs[last])), Some(ChromeHit::Tab(last)));
    // State with fewer tabs than the layout: slots past them hit nothing.
    let l = ChromeLayout::compute(CLIENT, 3, true);
    let s = state(2, 7, true);
    assert_eq!(l.hit(&s, center(l.tabs[1])), Some(ChromeHit::Tab(1)));
    assert_eq!(l.hit(&s, center(l.tabs[2])), None);
    for p in l.tabs.iter().chain(&l.tab_close).map(|&r| center(r)) {
        if let Some(ChromeHit::Tab(t) | ChromeHit::TabClose(t)) = l.hit(&s, p) {
            assert!(t < 2);
        }
    }
}

#[test]
fn tab_width_is_not_lost_to_rounding() {
    let l = ChromeLayout::compute((1920.0 / 1.25, 1080.0 / 1.25), 7, true);
    assert_eq!(l.tabs.len(), 7);
    assert!(
        l.tabs.iter().all(|t| (t.w - 136.29).abs() < 0.01),
        "{:?}",
        l.tabs
    );
}

#[test]
#[allow(clippy::cast_precision_loss)]
fn tabs_that_fit_are_all_shown_at_every_size() {
    for scale in [1.0_f32, 1.25, 1.5, 2.0] {
        for px in 600..4001_u32 {
            let w = px as f32 / scale;
            for open in [true, false] {
                for n in 1..33_usize {
                    let l = ChromeLayout::compute((w, 800.0), n, open);
                    let start = if open { 281.0 } else { 52.0 };
                    let avail = l.right_icons[0].x - 8.0 - 36.0 - start;
                    let per = avail / n as f32 - 1.0;
                    if per >= TAB_MIN_W {
                        assert_eq!(l.tabs.len(), n, "px {px} scale {scale} n {n}");
                        let want = per.min(200.0);
                        assert!(l.tabs.iter().all(|t| near(t.w, want)));
                    } else {
                        assert!(l.tabs.len() < n || n == 1, "px {px} scale {scale} n {n}");
                    }
                }
            }
        }
    }
}

#[test]
fn regions_scale_to_pixels() {
    let l = ChromeLayout::compute((1280.0 / 1.5, 800.0 / 1.5), 2, true);
    let r = l.regions(1.5);
    assert_eq!(r.caption_h, 66);
    // Close ends at the client edge; adjacent buttons share an edge (no gap, no overlap).
    assert_eq!(r.close.x + r.close.w, 1280);
    assert_eq!(r.maximize.x + r.maximize.w, r.close.x);
    assert_eq!(r.minimize.x + r.minimize.w, r.maximize.x);
    assert_eq!(r.close.h, 66);
    let area = r.text_area.expect("pane");
    assert_eq!((area.x, area.y), (422, 116));
    assert_eq!((area.x + area.w, area.y + area.h), (1280, 800));
}

/// The bar and the terminal share the pane, whole pixels each, at every scale.
#[test]
fn the_project_bar_is_over_the_terminal() {
    for scale in [1.0, 1.25, 1.5, 1.75, 2.0_f32] {
        for client in [(1280.0, 800.0), (640.0, 400.0), (300.0, 60.0), (0.0, 0.0)] {
            let l = ChromeLayout::compute(client, 1, true);
            let (pane, bar, terminal) = (l.pane, l.project_bar, l.terminal);
            assert_eq!((bar.x, bar.y, bar.w), (pane.x, pane.y, pane.w));
            assert_eq!((terminal.x, terminal.w), (pane.x, pane.w));
            assert!(near(bar.y + bar.h, terminal.y));
            assert!(near(terminal.y + terminal.h, pane.y + pane.h));
            assert!(bar.h >= 0.0 && terminal.h >= 0.0);
            let area = l.regions(scale).text_area.expect("terminal");
            let y = f64::from(terminal.y) * f64::from(scale);
            assert!((f64::from(area.y) - y).abs() <= 0.5, "{scale}");
        }
    }
}

#[test]
fn tiny_client_keeps_one_tab_visible() {
    let l = ChromeLayout::compute((640.0, 400.0), 5, true);
    assert_eq!(l.tabs.len(), 1);
    assert_eq!(l.tab_in_slot(0, 4), 4);
    assert!(l.tabs[0].w >= 0.0);
    let l = ChromeLayout::compute((0.0, 0.0), 1, true);
    assert_eq!(l.pane.h, 0.0);
    assert!(l.pane.w >= 0.0);
}

#[test]
fn no_tabs_puts_new_tab_at_the_start() {
    let l = ChromeLayout::compute(CLIENT, 0, false);
    assert!(l.tabs.is_empty() && l.tab_close.is_empty());
    assert!(near(l.new_tab.x, 52.0));
}
