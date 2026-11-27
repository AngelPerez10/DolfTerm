//! The sidebar: the sessions grouped by folder, the installed agents and the disabled controls
//! that arrive later (folder picker 3.4, search 3.3b, status filters Phase 4, archive).
//!
//! Measures are the prototype's, in DIPs: 10 DIP of padding, a 260 DIP interior, and the first
//! control 12 DIP below the title bar.
//!
//! Folder names and session titles are drawn, never logged (S17).
//!
//! The list does not scroll in 3.3a. When the rows do not fit above the footer, only the ones
//! that fit are drawn, and the list starts late enough that the active tab's row is always
//! among them (the same rule the tabs follow); the groups above are cut off.

use std::time::Duration;

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use super::draw::{glyph, hline, vline};
use super::theme::{
    BG, CHIP_BORDER, DISABLED, DONE_GREEN, GLYPH_ADD, HAIRLINE, ICON, SEARCH_BORDER, SURFACE_1,
    SURFACE_2, SURFACE_3, TAB_ACTIVE, TAB_HOVER, TEXT, TEXT_SECONDARY,
};
use super::{ChromeHit, ChromeLayout, ChromeState};
use crate::PaneId;

/// The agent CLIs looked for on `PATH`, with the logo that stands for each.
pub const AGENTS: [(&str, LogoId); 8] = [
    ("claude", LogoId::Claude),
    ("codex", LogoId::OpenAi),
    ("gemini", LogoId::Gemini),
    ("antigravity", LogoId::Antigravity),
    ("grok", LogoId::Grok),
    ("copilot", LogoId::Copilot),
    ("opencode", LogoId::Opencode),
    ("junie", LogoId::Junie),
];

/// Space between the sidebar edge and its controls.
pub const PAD: f32 = 10.0;
/// Gap between the title bar and the first control.
pub const TOP_GAP: f32 = 12.0;
/// Height of the New session and folder buttons.
pub const BUTTON_H: f32 = 38.0;
/// Width of the folder button (a square).
pub const FOLDER_W: f32 = 38.0;
/// Gap between the New session and folder buttons.
pub const BUTTON_GAP: f32 = 8.0;
/// Corner radius of the buttons, the search box and the segmented control.
pub const CONTROL_RADIUS: f32 = 8.0;
/// Height of the search box and of the segmented control.
pub const FIELD_H: f32 = 36.0;
/// Vertical gap between the controls above the list.
pub const CONTROL_GAP: f32 = 10.0;
/// Corner radius of a segment of the segmented control.
pub const SEGMENT_RADIUS: f32 = 5.0;
/// Padding inside the segmented control.
pub const SEGMENT_PAD: f32 = 3.0;
/// Height of a group header.
pub const HEADER_H: f32 = 28.0;
/// Height of a session row.
pub const ROW_H: f32 = 44.0;
/// Space above every group header but the first.
pub const GROUP_GAP: f32 = 8.0;
/// Corner radius of the row fills.
pub const ROW_RADIUS: f32 = 8.0;
/// Side of the logos (rows and footer).
pub const LOGO: f32 = 16.0;
/// Offset of the row logo from the left edge of the row.
pub const ROW_LOGO_X: f32 = 12.0;
/// Offset of the row title (and of the button and search labels) from the left edge.
pub const ROW_TITLE_X: f32 = 36.0;
/// Space between the age and the right edge of a row.
pub const ROW_AGE_PAD: f32 = 12.0;
/// Space after a title before the text that follows it.
pub const ROW_TITLE_GAP: f32 = 8.0;
/// Distance from the bottom of the sidebar to the footer hairline.
pub const FOOTER_H: f32 = 84.0;
/// Distance between the left edges of two footer logos.
pub const AGENT_STRIDE: f32 = 33.0;
/// Distance from the bottom of the sidebar to the centre of the `Archived` line.
pub const ARCHIVED_FROM_BOTTOM: f32 = 22.0;
/// Space between the list and the footer hairline.
const LIST_BOTTOM_GAP: f32 = 8.0;
/// Side of the status square on a row logo.
pub const STATUS: f32 = 8.0;
/// How far the status square sticks out of the logo's top-right corner, right and up.
pub const STATUS_OFFSET: f32 = 3.0;
/// Number of dots of the Working spinner.
pub const SPINNER_DOTS: u8 = 8;
/// Diameter of a spinner dot.
const SPINNER_DOT: f32 = 2.0;
/// Radius of the circle the spinner dots sit on (to their centres).
const SPINNER_RADIUS: f32 = 3.0;
/// Diameter of the disc in the row's fill under the spinner, which hides the logo behind it.
const SPINNER_DISC: f32 = 10.0;
/// Diameter of the Done dot.
const DONE_DOT: f32 = 7.0;
/// Width of the ring in the row's fill around the Done dot.
const DONE_RING: f32 = 1.0;
/// Offset and height of the title of a row with a status.
const STATUS_TITLE_Y: f32 = 6.0;
const STATUS_TITLE_H: f32 = 18.0;
/// Offset and height of the status subtitle.
const SUBTITLE_Y: f32 = 22.0;
const SUBTITLE_H: f32 = 16.0;

/// What the sidebar shows: one row per session and the agents found on `PATH`.
#[derive(Debug, Clone, Default)]
pub struct SidebarView {
    pub rows: Vec<SessionRow>,
    pub agents: Vec<LogoId>,
}

/// One session in the sidebar list.
#[derive(Debug, Clone)]
pub struct SessionRow {
    /// Index of the tab of the session.
    pub tab: usize,
    /// The pane of that tab the session runs in.
    pub pane: PaneId,
    /// The pane has its tab's focus: in the active tab, its row is the highlighted one.
    pub focused: bool,
    pub title: String,
    pub logo: LogoId,
    /// Last component of the folder the tab was started in.
    pub group: String,
    /// Time since the session last changed.
    pub age: Duration,
    /// What the agent of the session is doing.
    pub status: RowStatus,
}

/// What a session row says about its agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowStatus {
    /// No agent, or nothing to say: the title alone, centred.
    None,
    /// The agent is working: a spinner on the logo whose lit dot is `phase` (taken modulo
    /// [`SPINNER_DOTS`]), and a `Working` subtitle.
    Working { phase: u8 },
    /// The agent finished: a green dot on the logo and a green `Done` subtitle.
    Done,
}

/// Where the fixed parts of an open sidebar go, in DIPs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SidebarParts {
    pub new_session: RectF,
    /// Disabled until 3.4.
    pub folder: RectF,
    /// Disabled until 3.3b.
    pub search: RectF,
    /// All / Waiting / Working.
    pub segments: RectF,
    /// Where the groups and rows go.
    pub list: RectF,
    /// Row `y` of the footer hairline.
    pub footer_y: f32,
    /// Row `y` of the centre of the `Archived` line.
    pub archived_y: f32,
}

impl SidebarParts {
    /// Places the parts in the sidebar rectangle `sb`.
    #[must_use]
    pub fn compute(sb: RectF) -> SidebarParts {
        let x = sb.x + PAD;
        let w = (sb.w - 2.0 * PAD).max(0.0);
        let y = sb.y + TOP_GAP;
        let folder_w = FOLDER_W.min(w);
        let new_w = (w - folder_w - BUTTON_GAP).max(0.0);
        let search_y = y + BUTTON_H + CONTROL_GAP;
        let segments_y = search_y + FIELD_H + CONTROL_GAP;
        let list_y = segments_y + FIELD_H + CONTROL_GAP + 2.0;
        let footer_y = sb.y + sb.h - FOOTER_H;
        SidebarParts {
            new_session: RectF {
                x,
                y,
                w: new_w,
                h: BUTTON_H,
            },
            folder: RectF {
                x: x + w - folder_w,
                y,
                w: folder_w,
                h: BUTTON_H,
            },
            search: RectF {
                x,
                y: search_y,
                w,
                h: FIELD_H,
            },
            segments: RectF {
                x,
                y: segments_y,
                w,
                h: FIELD_H,
            },
            list: RectF {
                x,
                y: list_y,
                w,
                h: (footer_y - LIST_BOTTOM_GAP - list_y).max(0.0),
            },
            footer_y,
            archived_y: sb.y + sb.h - ARCHIVED_FROM_BOTTOM,
        }
    }
}

/// The groups of `rows`, as `(folder name, indices into rows)`.
///
/// Groups come in the order of their first tab and, inside a group, rows follow the tab order.
#[must_use]
pub fn group_rows(rows: &[SessionRow]) -> Vec<(String, Vec<usize>)> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by_key(|&i| rows[i].tab);
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for i in order {
        match groups.iter_mut().find(|(name, _)| *name == rows[i].group) {
            Some((_, members)) => members.push(i),
            None => groups.push((rows[i].group.clone(), vec![i])),
        }
    }
    groups
}

/// How long ago something happened: `now` under a minute, then whole minutes, hours and days.
#[must_use]
pub fn relative_age(d: Duration) -> String {
    let secs = d.as_secs();
    if secs < 60 {
        "now".to_owned()
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86_400)
    }
}

/// One thing in the visible part of the list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum ListItem {
    /// The header of the group `group` (an index into the live groups).
    Header { group: usize, rect: RectF },
    /// The session `row` (an index into [`SidebarView::rows`]).
    Row { row: usize, rect: RectF },
}

/// The groups of the rows whose tab exists in `s`.
fn live_groups(s: &ChromeState) -> Vec<(String, Vec<usize>)> {
    let mut groups = group_rows(&s.sidebar.rows);
    for (_, members) in &mut groups {
        members.retain(|&i| s.sidebar.rows[i].tab < s.tabs.len());
    }
    groups.retain(|(_, members)| !members.is_empty());
    groups
}

/// Places the part of the list that is visible, with its group headers (see the module docs for
/// the overflow rule).
pub(super) fn list_items(list: RectF, s: &ChromeState) -> Vec<ListItem> {
    let groups = live_groups(s);
    // The whole list in order: `(group, None)` is a header, `(group, Some(row))` a row.
    let flat: Vec<(usize, Option<usize>)> = groups
        .iter()
        .enumerate()
        .flat_map(|(g, (_, members))| {
            std::iter::once((g, None)).chain(members.iter().map(move |&r| (g, Some(r))))
        })
        .collect();
    let active_row = s.sidebar.rows.iter().position(|r| is_active(s, r));
    let bottom = list.y + list.h;
    let place = |start: usize| -> Vec<ListItem> {
        let mut items = Vec::new();
        let mut y = list.y;
        let mut cursor = start;
        // Starting inside a group: its header comes first.
        let mut pending_header = flat.get(start).and_then(|&(group, row)| row.map(|_| group));
        while pending_header.is_some() || cursor < flat.len() {
            let (group, row) = if let Some(group) = pending_header.take() {
                (group, None)
            } else {
                cursor += 1;
                flat[cursor - 1]
            };
            let (h, gap) = match row {
                None if y > list.y => (HEADER_H, GROUP_GAP),
                None => (HEADER_H, 0.0),
                Some(_) => (ROW_H, 0.0),
            };
            let rect = RectF {
                x: list.x,
                y: y + gap,
                w: list.w,
                h,
            };
            if rect.y + h > bottom {
                break;
            }
            y = rect.y + h;
            items.push(match row {
                None => ListItem::Header { group, rect },
                Some(row) => ListItem::Row { row, rect },
            });
        }
        items
    };
    let shows_active = |items: &[ListItem]| {
        active_row.is_none_or(|a| {
            items
                .iter()
                .any(|it| matches!(it, ListItem::Row { row, .. } if *row == a))
        })
    };
    (0..flat.len().max(1))
        .map(place)
        .find(|items| shows_active(items))
        .unwrap_or_else(|| place(0))
}

/// The sidebar element under `p`: a button or a session row; `None` elsewhere, including the
/// disabled controls (they do nothing yet) and the group headers.
pub(super) fn hit(l: &ChromeLayout, s: &ChromeState, p: (f32, f32)) -> Option<ChromeHit> {
    let parts = l.sidebar_parts?;
    if parts.new_session.contains(p) {
        return Some(ChromeHit::NewSession);
    }
    if parts.folder.contains(p) {
        return Some(ChromeHit::Folder);
    }
    list_items(parts.list, s)
        .into_iter()
        .find_map(|it| match it {
            ListItem::Row { row, rect } if rect.contains(p) => {
                let r = &s.sidebar.rows[row];
                Some(ChromeHit::SessionRow {
                    tab: r.tab,
                    pane: r.pane,
                })
            }
            _ => None,
        })
}

/// Draws the sidebar of `l` in the state `s`; nothing when it is closed.
///
/// The folder button, the search box, the Waiting and Working segments and `Archived` are drawn
/// disabled and never show a hover: they have no behaviour yet. No counts are shown for them.
/// The prototype's shadow under the buttons is a translucent black over the black background,
/// so it is not drawn.
pub fn draw_sidebar(c: &mut dyn Canvas, l: &ChromeLayout, s: &ChromeState) {
    let (Some(sb), Some(parts)) = (l.sidebar, l.sidebar_parts) else {
        return;
    };
    c.fill_rect(sb, BG);
    vline(c, sb.x + sb.w, sb.y, sb.y + sb.h, HAIRLINE);

    draw_new_session(c, parts.new_session, s.hover == Some(ChromeHit::NewSession));
    draw_folder_button(c, parts.folder);
    draw_search(c, parts.search);
    draw_segments(c, parts.segments);
    draw_list(c, &parts, s);
    draw_footer(c, sb, &parts, s);
}

fn draw_new_session(c: &mut dyn Canvas, r: RectF, hot: bool) {
    c.fill_round_rect(r, CONTROL_RADIUS, if hot { SURFACE_3 } else { SURFACE_2 });
    glyph(
        c,
        RectF {
            x: r.x + 10.0,
            y: r.y,
            w: 20.0,
            h: r.h,
        },
        GLYPH_ADD,
        TextStyle::Glyph,
        TEXT,
    );
    let shortcut = "Ctrl+Shift+T";
    let shortcut_w = c.measure(shortcut, TextStyle::Small).ceil();
    let shortcut_x = r.x + r.w - 12.0 - shortcut_w;
    c.text(
        RectF {
            x: shortcut_x,
            y: r.y,
            w: shortcut_w,
            h: r.h,
        },
        shortcut,
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::End,
    );
    c.text(
        RectF {
            x: r.x + ROW_TITLE_X,
            y: r.y,
            w: (shortcut_x - ROW_TITLE_GAP - r.x - ROW_TITLE_X).max(0.0),
            h: r.h,
        },
        "New session",
        TextStyle::Body,
        TEXT,
        Align::Start,
    );
}

fn draw_folder_button(c: &mut dyn Canvas, r: RectF) {
    c.fill_round_rect(r, CONTROL_RADIUS, SURFACE_2);
    c.stroke_round_rect(
        RectF {
            x: r.x + 11.0,
            y: r.y + 13.0,
            w: 16.0,
            h: 12.0,
        },
        2.0,
        1.5,
        DISABLED,
    );
}

fn draw_search(c: &mut dyn Canvas, r: RectF) {
    c.fill_round_rect(r, CONTROL_RADIUS, SURFACE_1);
    c.stroke_round_rect(r, CONTROL_RADIUS, 1.0, SEARCH_BORDER);
    c.stroke_round_rect(
        RectF {
            x: r.x + 13.0,
            y: r.y + 12.0,
            w: 10.0,
            h: 10.0,
        },
        5.0,
        1.5,
        DISABLED,
    );
    c.line(
        (r.x + 21.5, r.y + 20.5),
        (r.x + 25.0, r.y + 24.0),
        1.5,
        DISABLED,
    );
    c.text(
        RectF {
            x: r.x + ROW_TITLE_X,
            y: r.y,
            w: (r.w - ROW_TITLE_X - 40.0).max(0.0),
            h: r.h,
        },
        "Search agents",
        TextStyle::Body,
        DISABLED,
        Align::Start,
    );
    let chip = RectF {
        x: r.x + r.w - 28.0,
        y: r.y + 9.0,
        w: 18.0,
        h: 18.0,
    };
    c.stroke_round_rect(chip, 4.0, 1.0, CHIP_BORDER);
    c.text(chip, "/", TextStyle::Tiny, DISABLED, Align::Center);
}

fn draw_segments(c: &mut dyn Canvas, r: RectF) {
    c.fill_round_rect(r, CONTROL_RADIUS, SURFACE_1);
    let w = (r.w - 4.0 * SEGMENT_PAD) / 3.0;
    for (i, (label, selected)) in [("All", true), ("Waiting", false), ("Working", false)]
        .into_iter()
        .enumerate()
    {
        #[allow(clippy::cast_precision_loss)]
        let seg = RectF {
            x: r.x + SEGMENT_PAD + i as f32 * (w + SEGMENT_PAD),
            y: r.y + SEGMENT_PAD,
            w,
            h: r.h - 2.0 * SEGMENT_PAD,
        };
        let color = if selected {
            c.fill_round_rect(seg, SEGMENT_RADIUS, SURFACE_3);
            TEXT
        } else {
            DISABLED
        };
        c.text(seg, label, TextStyle::Body, color, Align::Center);
    }
}

fn draw_list(c: &mut dyn Canvas, parts: &SidebarParts, s: &ChromeState) {
    let items = list_items(parts.list, s);
    if items.is_empty() {
        draw_empty(c, parts.list);
        return;
    }
    let groups = live_groups(s);
    for item in items {
        match item {
            ListItem::Header { group, rect } => {
                let name = groups.get(group).map_or("", |(name, _)| name.as_str());
                c.text(
                    RectF {
                        x: rect.x + 6.0,
                        w: (rect.w - 12.0).max(0.0),
                        ..rect
                    },
                    name,
                    TextStyle::Label,
                    TEXT_SECONDARY,
                    Align::Start,
                );
            }
            ListItem::Row { row, rect } => draw_row(c, s, row, rect),
        }
    }
}

/// Whether `row` is the row of the active tab's focused pane.
fn is_active(s: &ChromeState, row: &SessionRow) -> bool {
    row.tab == s.active && row.focused
}

fn draw_row(c: &mut dyn Canvas, s: &ChromeState, row: usize, r: RectF) {
    let view = &s.sidebar.rows[row];
    let hovered = s.hover
        == Some(ChromeHit::SessionRow {
            tab: view.tab,
            pane: view.pane,
        });
    let active = is_active(s, view);
    let fill = if active {
        TAB_ACTIVE
    } else if hovered {
        TAB_HOVER
    } else {
        BG
    };
    if fill != BG {
        c.fill_round_rect(r, ROW_RADIUS, fill);
    }
    let logo = RectF {
        x: r.x + ROW_LOGO_X,
        y: r.y + (r.h - LOGO) / 2.0,
        w: LOGO,
        h: LOGO,
    };
    c.logo(view.logo, logo);
    let status = RectF {
        x: logo.x + logo.w - STATUS + STATUS_OFFSET,
        y: logo.y - STATUS_OFFSET,
        w: STATUS,
        h: STATUS,
    };
    match view.status {
        RowStatus::None => {}
        RowStatus::Working { phase } => draw_spinner(c, status, phase, fill),
        RowStatus::Done => draw_done_dot(c, status, fill),
    }
    let age = relative_age(view.age);
    let age_w = c.measure(&age, TextStyle::Small).ceil();
    let age_x = r.x + r.w - ROW_AGE_PAD - age_w;
    c.text(
        RectF {
            x: age_x,
            w: age_w,
            ..r
        },
        &age,
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::End,
    );
    let fg: Color = if active { TEXT } else { ICON };
    let column = RectF {
        x: r.x + ROW_TITLE_X,
        w: (age_x - ROW_TITLE_GAP - r.x - ROW_TITLE_X).max(0.0),
        ..r
    };
    let subtitle = match view.status {
        RowStatus::None => None,
        RowStatus::Working { .. } => Some(("Working", TEXT_SECONDARY)),
        RowStatus::Done => Some(("Done", DONE_GREEN)),
    };
    let title = display_title(&view.title, view.logo != LogoId::Terminal);
    let Some((label, label_color)) = subtitle else {
        c.text(column, title, TextStyle::Body, fg, Align::Start);
        return;
    };
    c.text(
        RectF {
            y: r.y + STATUS_TITLE_Y,
            h: STATUS_TITLE_H,
            ..column
        },
        title,
        TextStyle::Body,
        fg,
        Align::Start,
    );
    c.text(
        RectF {
            y: r.y + SUBTITLE_Y,
            h: SUBTITLE_H,
            ..column
        },
        label,
        TextStyle::Small,
        label_color,
        Align::Start,
    );
}

/// The title a row shows. An agent row (`agent_row`) drops the status symbols agents put in
/// front of their title (Claude Code's `✳`, braille spinners, bullets) and the spaces after
/// them: the row already shows the agent's state. Letters and digits are never dropped, and a
/// title made only of such symbols is shown whole.
#[must_use]
pub fn display_title(title: &str, agent_row: bool) -> &str {
    if !agent_row {
        return title;
    }
    let Some(first) = title.chars().next() else {
        return title;
    };
    if !is_status_symbol(first) {
        return title;
    }
    let rest = title.trim_start_matches(|ch: char| is_status_symbol(ch) || ch.is_whitespace());
    if rest.is_empty() { title } else { rest }
}

/// Whether `ch` is a symbol agents use to show their state in the title.
fn is_status_symbol(ch: char) -> bool {
    // The Dingbats block also holds the circled digits U+2776-U+2793, which are numeric: a
    // title such as "➊ step" keeps its digit.
    !ch.is_alphanumeric()
        && matches!(ch,
            '\u{2700}'..='\u{27BF}'
            | '\u{00B7}'
            | '\u{2022}'
            | '\u{25CF}'
            | '\u{25CB}'
            | '\u{25D0}'..='\u{25D3}'
            | '\u{2800}'..='\u{28FF}')
}

/// The Working spinner in the status square `sq`, over a disc in the row's fill `fill` that
/// hides the logo behind it: [`SPINNER_DOTS`] dots on a circle, clockwise from the top. The dot
/// `phase` is lit, the one before it fades, the rest are dim (the canvas has no alpha, so the
/// trail is three solid colours).
fn draw_spinner(c: &mut dyn Canvas, sq: RectF, phase: u8, fill: Color) {
    let lit = phase % SPINNER_DOTS;
    let trail = (lit + SPINNER_DOTS - 1) % SPINNER_DOTS;
    let (cx, cy) = (sq.x + sq.w / 2.0, sq.y + sq.h / 2.0);
    c.fill_round_rect(
        RectF {
            x: cx - SPINNER_DISC / 2.0,
            y: cy - SPINNER_DISC / 2.0,
            w: SPINNER_DISC,
            h: SPINNER_DISC,
        },
        SPINNER_DISC / 2.0,
        fill,
    );
    for k in 0..SPINNER_DOTS {
        let angle = f32::from(k) * std::f32::consts::TAU / f32::from(SPINNER_DOTS);
        let (x, y) = (
            cx + SPINNER_RADIUS * angle.sin(),
            cy - SPINNER_RADIUS * angle.cos(),
        );
        let color = if k == lit {
            TEXT
        } else if k == trail {
            TEXT_SECONDARY
        } else {
            DISABLED
        };
        c.fill_round_rect(
            RectF {
                x: x - SPINNER_DOT / 2.0,
                y: y - SPINNER_DOT / 2.0,
                w: SPINNER_DOT,
                h: SPINNER_DOT,
            },
            SPINNER_DOT / 2.0,
            color,
        );
    }
}

/// The Done dot, centred in the status square `sq`, over a ring in the row's fill `fill` that
/// sets it apart from the logo.
fn draw_done_dot(c: &mut dyn Canvas, sq: RectF, fill: Color) {
    let (cx, cy) = (sq.x + sq.w / 2.0, sq.y + sq.h / 2.0);
    let disc = |d: f32| RectF {
        x: cx - d / 2.0,
        y: cy - d / 2.0,
        w: d,
        h: d,
    };
    let ring = DONE_DOT + 2.0 * DONE_RING;
    c.fill_round_rect(disc(ring), ring / 2.0, fill);
    c.fill_round_rect(disc(DONE_DOT), DONE_DOT / 2.0, DONE_GREEN);
}

fn draw_empty(c: &mut dyn Canvas, list: RectF) {
    let mid = list.y + list.h / 2.0;
    let line = |y: f32| RectF {
        x: list.x,
        y: y - 10.0,
        w: list.w,
        h: 20.0,
    };
    c.text(
        line(mid - 10.0),
        "No agents running",
        TextStyle::BodyMed,
        TEXT,
        Align::Center,
    );
    c.text(
        line(mid + 10.0),
        "Start Claude Code, Codex, Gemini\u{2026} in any tab",
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::Center,
    );
}

fn draw_footer(c: &mut dyn Canvas, sb: RectF, parts: &SidebarParts, s: &ChromeState) {
    let x = sb.x + PAD;
    hline(c, x, x + parts.list.w, parts.footer_y, HAIRLINE);
    for (k, &id) in s.sidebar.agents.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let cx = x + 4.0 + 15.0 + k as f32 * AGENT_STRIDE;
        c.logo(
            id,
            RectF {
                x: cx - LOGO / 2.0,
                y: parts.footer_y + 25.0 - LOGO / 2.0,
                w: LOGO,
                h: LOGO,
            },
        );
    }
    let y = parts.archived_y;
    c.stroke_round_rect(
        RectF {
            x: x + 6.0,
            y: y - 7.0,
            w: 15.0,
            h: 5.0,
        },
        1.0,
        1.5,
        DISABLED,
    );
    c.stroke_round_rect(
        RectF {
            x: x + 8.0,
            y: y - 2.0,
            w: 11.0,
            h: 9.0,
        },
        1.0,
        1.5,
        DISABLED,
    );
    c.text(
        RectF {
            x: x + 32.0,
            y: y - 10.0,
            w: (parts.list.w - 32.0 - 6.0).max(0.0),
            h: 20.0,
        },
        "Archived",
        TextStyle::Body,
        DISABLED,
        Align::Start,
    );
}

#[cfg(test)]
mod tests;
