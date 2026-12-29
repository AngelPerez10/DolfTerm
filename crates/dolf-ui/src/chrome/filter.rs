//! The sidebar's filter: the search box, the All / Waiting / Working control, and which session
//! rows they leave.
//!
//! Waiting stays disabled: nothing tells yet that an agent waits for the user (Phase 4), and the
//! sidebar never invents a state.
//!
//! Security rule S27: the filter's text is drawn, never logged.

#[cfg(test)]
mod tests;

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use super::ChromeHit;
use super::sidebar::{
    AGENTS, CONTROL_RADIUS, ROW_TITLE_X, RowStatus, SEGMENT_PAD, SEGMENT_RADIUS, SessionRow,
    SidebarParts, display_title,
};
use super::theme::{
    CHIP_BORDER, CONTROL_INSET, DISABLED, ICON, LABEL, MUTED_LABEL, SEARCH_BORDER, SURFACE_3, TEXT,
    TEXT_SECONDARY,
};
use crate::text_field::{FieldLayout, FieldView};

/// What the search box says while it is empty, and the list when nothing is left.
pub(super) const SEARCH_PLACEHOLDER: &str = "Search agents";
pub(super) const NO_MATCHES: &str = "No sessions match";

/// Space between a segment's label and its count.
const COUNT_GAP: f32 = 5.0;
/// Space between the search text and the right edge of the box, and with the `/` chip there.
const SEARCH_END: f32 = 10.0;
const SEARCH_END_CHIP: f32 = 40.0;

/// A segment of the control over the list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StatusFilter {
    #[default]
    All,
    /// Disabled (see the module docs).
    Waiting,
    Working,
}

/// The segments, left to right, with their labels.
const SEGMENTS: [(StatusFilter, &str); 3] = [
    (StatusFilter::All, "All"),
    (StatusFilter::Waiting, "Waiting"),
    (StatusFilter::Working, "Working"),
];

/// How many sessions match the text, in total and working.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatusCounts {
    pub all: usize,
    pub working: usize,
}

/// What the filter shows and does to the list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FilterView {
    pub selected: StatusFilter,
    pub counts: StatusCounts,
    /// Sessions the filter leaves out of the list.
    pub hidden: usize,
}

/// The rows the sidebar shows: a text and a status.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RowFilter {
    /// What a row must hold, in lowercase; empty for any.
    needle: String,
    status: StatusFilter,
}

/// Only the length of the text (S27).
impl std::fmt::Debug for RowFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RowFilter")
            .field("len", &self.needle.len())
            .field("status", &self.status)
            .finish()
    }
}

impl RowFilter {
    /// The rows with `text` (in any case; the spaces around it do not count) and `status`.
    #[must_use]
    pub fn new(text: &str, status: StatusFilter) -> RowFilter {
        RowFilter {
            needle: text.trim().to_lowercase(),
            status,
        }
    }

    /// Whether a session holds the text: in its title as the row shows it, in the name of its
    /// agent or in its folder.
    fn has_text(&self, title: &str, logo: LogoId, group: &str) -> bool {
        if self.needle.is_empty() {
            return true;
        }
        let agent = AGENTS.iter().find(|(_, l)| *l == logo);
        [
            display_title(title, logo != LogoId::Terminal),
            agent.map_or("", |(name, _)| *name),
            group,
        ]
        .into_iter()
        .any(|s| s.to_lowercase().contains(&self.needle))
    }

    fn has_status(&self, working: bool) -> bool {
        match self.status {
            StatusFilter::All => true,
            StatusFilter::Working => working,
            // Nothing says it yet.
            StatusFilter::Waiting => false,
        }
    }

    /// Whether the row of a working session is shown (then its spinner moves).
    #[must_use]
    pub fn shows_working(&self, title: &str, logo: LogoId, group: &str) -> bool {
        self.has_status(true) && self.has_text(title, logo, group)
    }

    /// Leaves in `rows` the ones to show, and says what the control shows.
    pub fn apply(&self, rows: &mut Vec<SessionRow>) -> FilterView {
        let total = rows.len();
        let working = |r: &SessionRow| matches!(r.status, RowStatus::Working { .. });
        rows.retain(|r| self.has_text(&r.title, r.logo, &r.group));
        let counts = StatusCounts {
            all: rows.len(),
            working: rows.iter().filter(|r| working(r)).count(),
        };
        rows.retain(|r| self.has_status(working(r)));
        FilterView {
            selected: self.status,
            counts,
            hidden: total - rows.len(),
        }
    }
}

/// The rectangle of the segment `i` of the control in `r`.
fn segment_rect(r: RectF, i: usize) -> RectF {
    let w = ((r.w - 4.0 * SEGMENT_PAD) / 3.0).max(0.0);
    #[allow(clippy::cast_precision_loss)] // three segments
    let left = i as f32 * (w + SEGMENT_PAD);
    RectF {
        x: r.x + SEGMENT_PAD + left,
        y: r.y + SEGMENT_PAD,
        w,
        h: r.h - 2.0 * SEGMENT_PAD,
    }
}

/// The search box or the segment under `p`.
pub(super) fn hit(parts: &SidebarParts, p: (f32, f32)) -> Option<ChromeHit> {
    if parts.search.contains(p) {
        return Some(ChromeHit::Search);
    }
    SEGMENTS
        .iter()
        .enumerate()
        .find(|&(i, _)| segment_rect(parts.segments, i).contains(p))
        .map(|(_, &(status, _))| ChromeHit::Status(status))
}

/// The rectangle of the segment `status` of the control in `r`.
pub(super) fn status_rect(r: RectF, status: StatusFilter) -> Option<RectF> {
    SEGMENTS
        .iter()
        .position(|(s, _)| *s == status)
        .map(|i| segment_rect(r, i))
}

/// What the segment `status` says.
pub(super) fn label(status: StatusFilter) -> &'static str {
    let of = SEGMENTS.iter().find(|(s, _)| *s == status);
    of.map_or("", |(_, label)| label)
}

/// Draws the search box in `r`; returns the layout of its text. The `/` chip goes while the
/// field is in use.
pub(super) fn draw_search(c: &mut dyn Canvas, r: RectF, search: &FieldView<'_>) -> FieldLayout {
    let used = search.focused || !search.field.is_empty();
    let border = if search.focused { TEXT } else { SEARCH_BORDER };
    c.fill_round_rect(r, CONTROL_RADIUS, CONTROL_INSET);
    c.stroke_round_rect(r, CONTROL_RADIUS, 1.0, border);
    super::draw::glyph(
        c,
        RectF {
            x: r.x + 10.0,
            w: 20.0,
            ..r
        },
        '\u{E721}',
        TextStyle::GlyphLarge,
        ICON,
    );
    let end = if used { SEARCH_END } else { SEARCH_END_CHIP };
    let text = RectF {
        x: r.x + ROW_TITLE_X,
        w: (r.w - ROW_TITLE_X - end).max(0.0),
        ..r
    };
    let laid = search.draw(c, text, TextStyle::Body, SEARCH_PLACEHOLDER);
    if !used {
        let chip = RectF {
            x: r.x + r.w - 28.0,
            y: r.y + 9.0,
            w: 18.0,
            h: 18.0,
        };
        c.stroke_round_rect(chip, 4.0, 1.0, CHIP_BORDER);
        c.text(chip, "/", TextStyle::Tiny, TEXT_SECONDARY, Align::Center);
    }
    laid
}

/// Draws the control in `r`, with the count of every segment that has sessions.
pub(super) fn draw_segments(
    c: &mut dyn Canvas,
    r: RectF,
    view: &FilterView,
    hover: Option<ChromeHit>,
) {
    c.fill_round_rect(r, CONTROL_RADIUS, CONTROL_INSET);
    for (i, (status, label)) in SEGMENTS.into_iter().enumerate() {
        let seg = segment_rect(r, i);
        let (color, count) = match status {
            StatusFilter::Waiting => {
                let width = c.measure(label, TextStyle::Small);
                let shift = if seg.w >= width + 12.0 { 6.0 } else { 0.0 };
                if shift > 0.0 {
                    let dot = RectF {
                        x: seg.x + (seg.w - width) / 2.0 - shift,
                        y: seg.y + seg.h / 2.0 - 3.0,
                        w: 6.0,
                        h: 6.0,
                    };
                    c.fill_round_rect(dot, 3.0, DISABLED);
                }
                let text = RectF {
                    x: seg.x + 2.0 * shift,
                    w: seg.w - 2.0 * shift,
                    ..seg
                };
                c.text(text, label, TextStyle::Small, MUTED_LABEL, Align::Center);
                continue;
            }
            s if s == view.selected => {
                c.fill_round_rect(seg, SEGMENT_RADIUS, SURFACE_3);
                (TEXT, view.counts.of(s))
            }
            s if hover == Some(ChromeHit::Status(s)) => (TEXT, view.counts.of(s)),
            s => (LABEL, view.counts.of(s)),
        };
        let spinner =
            (status == StatusFilter::Working && count > 0).then_some(if status == view.selected {
                SURFACE_3
            } else {
                CONTROL_INSET
            });
        draw_label(c, seg, label, count, color, spinner);
    }
}

/// `label` and, if there is any, the `count` after it, centred together in `seg`.
fn draw_label(
    c: &mut dyn Canvas,
    seg: RectF,
    label: &str,
    count: usize,
    color: Color,
    spinner: Option<Color>,
) {
    if count == 0 {
        c.text(seg, label, TextStyle::Body, color, Align::Center);
        return;
    }
    let count = count.to_string();
    let label_w = c.measure(label, TextStyle::Body);
    let count_w = c.measure(&count, TextStyle::Small);
    let extra = (seg.w - label_w - COUNT_GAP - count_w).max(0.0);
    let mut x = seg.x + extra / 2.0;
    if let Some(bg) = spinner.filter(|_| extra >= 15.0) {
        let mark = RectF {
            x: x - 7.0,
            y: seg.y + seg.h / 2.0 - 4.0,
            w: 8.0,
            h: 8.0,
        };
        super::sidebar::draw_spinner(c, mark, 1, bg);
        x += 7.0;
    }
    let label_r = RectF {
        x,
        w: label_w,
        ..seg
    };
    c.text(label_r, label, TextStyle::Body, color, Align::Start);
    let count_x = x + label_w + COUNT_GAP;
    let count_r = RectF {
        x: count_x,
        w: (seg.x + seg.w - count_x).max(0.0),
        ..seg
    };
    c.text(
        count_r,
        &count,
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::Start,
    );
}

/// What the list says when the filter leaves no row of the open sessions.
pub(super) fn draw_no_matches(c: &mut dyn Canvas, list: RectF) {
    let line = RectF {
        y: list.y + list.h / 2.0 - 10.0,
        h: 20.0,
        ..list
    };
    c.text(
        line,
        NO_MATCHES,
        TextStyle::Body,
        TEXT_SECONDARY,
        Align::Center,
    );
}

impl StatusCounts {
    pub(super) fn of(self, status: StatusFilter) -> usize {
        match status {
            StatusFilter::All => self.all,
            StatusFilter::Working => self.working,
            StatusFilter::Waiting => 0,
        }
    }
}
