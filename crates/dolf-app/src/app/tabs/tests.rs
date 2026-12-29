mod launch;
mod list;
mod panes;

use dolf_render::CellMetrics;
use dolf_term::GridSize;
use dolf_ui::SplitDir;
use dolf_window::RectPx;

use super::list::Tabs;
use super::*;

fn grid() -> GridSize {
    GridSize::new(80, 24)
}

fn three() -> (Tabs, [TabId; 3]) {
    let mut tabs = Tabs::default();
    let ids = [(); 3].map(|()| tabs.new_tab(grid()).unwrap());
    (tabs, ids)
}

/// The focused pane of the tab `tab`.
fn pane(tabs: &Tabs, tab: TabId) -> PaneId {
    tabs.get(tab).unwrap().focused_pane_id().unwrap()
}

/// Cells of 8 x 16 pixels.
pub(in crate::app) fn cell() -> CellMetrics {
    CellMetrics {
        width_px: 8.0,
        height_px: 16.0,
        baseline_px: 12.0,
        underline_y_px: 13.0,
        underline_h_px: 1.0,
        strike_y_px: 8.0,
    }
}

pub(in crate::app) fn area(w: i32, h: i32) -> RectPx {
    RectPx { x: 0, y: 0, w, h }
}

/// Splits the focused pane of the terminal tab `tab` (no session) and returns the new pane.
pub(crate) fn add_pane(tabs: &mut Tabs, tab: TabId) -> PaneId {
    let id = tabs.next_pane_id();
    let term = tabs.by_id(tab).unwrap().terminal_mut().unwrap();
    // Wide enough for eight halvings of the same pane.
    assert!(term.split(id, SplitDir::Right, area(100_000, 4000), cell(), 10.0));
    id
}

/// A tab of two panes side by side in `space`, the second focused: (tabs, tab, left, right).
pub(in crate::app) fn side_by_side(space: RectPx) -> (Tabs, TabId, PaneId, PaneId) {
    let (mut tabs, [a, ..]) = three();
    let first = pane(&tabs, a);
    let second = add_pane(&mut tabs, a);
    assert!(tabs.focus(0, second));
    tabs.by_id(a).unwrap().terminal_mut().unwrap().place(space);
    (tabs, a, first, second)
}

#[cfg(debug_assertions)]
#[test]
fn plan_and_agent_strips_reserve_room_before_the_terminal_is_resized() {
    use dolf_render::LogoId;
    use dolf_ui::chrome::sidebar::quota::{Meters, PaneUsage};
    use dolf_ui::views::usage::{UsageSource, fixture};
    let meters = Meters::new(&fixture(), UsageSource::Read("12:00".into()), |_, _| {
        Some(50)
    });
    for (dpi, height) in [(96, 34), (120, 43), (144, 51)] {
        let mut terminal = TerminalTab::new(PaneId(1), grid());
        let space = RectPx {
            x: 260,
            y: 36,
            ..area(800, 500)
        };
        for _ in 0..2 {
            terminal.place(space);
            let p = &mut terminal.panes[0];
            p.reserve_usage(&meters, 1, true, cell(), dpi);
            assert_eq!(
                p.rect,
                RectPx {
                    h: 500 - height,
                    ..space
                }
            );
            let (r, kind) = p.usage_strip.unwrap();
            assert_eq!(kind, PaneUsage::Plan);
            assert_eq!(
                r,
                RectPx {
                    y: 536 - height,
                    h: height,
                    ..space
                }
            );
            let _ = p.screen.on_layout(rect_size(p.rect), cell(), dpi);
            assert_eq!(
                p.screen.grid(),
                dolf_ui::grid_for(rect_size(p.rect), cell(), dolf_ui::padding_px(dpi)).unwrap()
            );
        }
        terminal.place(space);
        let p = &mut terminal.panes[0];
        p.reserve_usage(&meters, 50, true, cell(), dpi);
        assert_eq!(p.usage_strip, None);
        assert_eq!(p.rect, space);
        p.reserve_usage(&meters, 1, false, cell(), dpi);
        assert_eq!(p.usage_strip, None);
        p.agent.on_agent(Some(0), std::time::Instant::now());
        p.reserve_usage(&meters, 1, false, cell(), dpi);
        assert_eq!(p.usage_strip.unwrap().1, PaneUsage::Agent(LogoId::Claude));
        for small in [area(800, 110), area(215, 500)] {
            terminal.place(small);
            let p = &mut terminal.panes[0];
            p.reserve_usage(&meters, 1, true, cell(), dpi);
            assert_eq!(p.usage_strip, None);
            assert_eq!(p.rect, small);
        }
    }
}
