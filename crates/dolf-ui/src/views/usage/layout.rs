//! Where everything of Agent usage sits, in DIPs, already moved by the scroll offset.

mod metrics;
mod place;

use dolf_render::RectF;

use super::model::{KPIS, Range, UsageData, UsageLine, UsageSummary, summarize};
use metrics::PROVIDER_LEGEND_Y;
pub(super) use metrics::{
    AGENT_ROW_H, AGENT_ROWS_Y, HEAD_H, HEAT_AXIS_Y, HEAT_BODY_H, HEAT_CELL_H, HEAT_GAP,
    HEAT_LEGEND_Y, KPI_TWO_ROWS_MIN_W, LIMIT_COLUMN_MIN, LIMIT_COMPACT_H, MODEL_COLUMNS_Y,
    MODEL_ROW_H, PROVIDER_BAR_H, TOKENS_BODY_H, TOKENS_IN_H, TOKENS_LABEL_Y, TOKENS_OUT_H,
    section_pad,
};

/// What the view shows besides the data; the owner keeps it up to date.
#[derive(Debug, Clone)]
pub struct UsageViewState {
    pub range: Range,
    /// Agent filter, as an index into `UsageData::agents`.
    pub agent: Option<usize>,
    pub hover: Option<UsageHit>,
    pub pressed: Option<UsageHit>,
    /// DIPs scrolled down; keep it within [`clamp_scroll`].
    pub scroll: f32,
    /// No usage data: the view shows the empty state and never the numbers of the summary.
    pub empty: bool,
    pub source: UsageSource,
}

/// Where the data stands; the header and the empty state say it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UsageSource {
    /// The logs are being read for the first time.
    #[default]
    Reading,
    /// Read at this local time ("14:05").
    Read(String),
    /// The user turned the reading off.
    Off,
    /// The reading ended without an answer.
    Failed,
}

/// An element of the view the pointer can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageHit {
    Range(Range),
    /// A row of AGENTS, by index into `UsageData::agents`.
    Agent(usize),
    /// A row of MODELS, by index into `UsageData::models`.
    Model(usize),
    Esc,
}

/// A block: its header line and what goes under it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Section {
    pub head: RectF,
    pub body: RectF,
}

/// Where everything of the view sits. Rectangles are moved by the scroll offset and may lie
/// partly or wholly outside `pane`; graphics are clipped and controls must fit.
#[derive(Debug, Clone)]
pub struct UsageLayout {
    pub pane: RectF,
    /// Height of the whole content, without scroll.
    pub content_h: f32,
    pub title: RectF,
    pub subtitle: RectF,
    /// The segmented control and each of its segments. Zero-sized when the pane is too narrow.
    pub segmented: RectF,
    pub segments: [(Range, RectF); 4],
    pub esc: RectF,
    /// The empty-state message and its note; zero-sized when there is data.
    pub empty_note: RectF,
    pub kpis: [RectF; KPIS],
    /// Zero-sized, like its rows, when there is no limit to show.
    pub limits: Section,
    /// `(limit index, row)`.
    pub limit_rows: Vec<(usize, RectF)>,
    pub tokens: Section,
    pub heat: Section,
    pub models: Section,
    /// `(model index, row)`, at most [`MAX_MODEL_ROWS`].
    pub model_rows: Vec<(usize, RectF)>,
    /// The "N more" row; zero-sized when every model has a row.
    pub more: RectF,
    pub agents: Section,
    /// `(agent index, row)`.
    pub agent_rows: Vec<(usize, RectF)>,
    pub agent_note: RectF,
}

/// Whether `r` has an area and lies wholly inside `pane`; required for text and hit testing.
pub(super) fn visible(pane: RectF, r: RectF) -> bool {
    r.w > 0.0
        && r.h > 0.0
        && r.x >= pane.x
        && r.y >= pane.y
        && r.x + r.w <= pane.x + pane.w
        && r.y + r.h <= pane.y + pane.h
}

/// Where the shares of the companies go, at the top of the body of MODELS.
pub(super) fn providers_legend(body: RectF) -> RectF {
    // Reserve two lines for the four possible shares in narrow tables.
    let half = if body.w < 416.0 { 16.0 } else { 8.0 };
    RectF {
        y: body.y + PROVIDER_LEGEND_Y + 8.0 - half,
        h: 2.0 * half,
        ..body
    }
}

impl UsageLayout {
    /// The element under `p`; only what is drawn (wholly inside the pane) answers.
    #[must_use]
    pub fn hit(&self, p: (f32, f32)) -> Option<UsageHit> {
        let here = |r: RectF| visible(self.pane, r) && r.contains(p);
        if let Some((range, _)) = self.segments.iter().find(|(_, r)| here(*r)) {
            return Some(UsageHit::Range(*range));
        }
        if here(self.esc) {
            return Some(UsageHit::Esc);
        }
        if let Some((m, _)) = self.model_rows.iter().find(|(_, r)| here(*r)) {
            return Some(UsageHit::Model(*m));
        }
        self.agent_rows
            .iter()
            .find(|(_, r)| here(*r))
            .map(|(a, _)| UsageHit::Agent(*a))
    }
}

/// `scroll` limited to `0..=content_h - pane_h` (0 when the content fits or a value is not a
/// number).
#[must_use]
pub fn clamp_scroll(scroll: f32, content_h: f32, pane_h: f32) -> f32 {
    let max = content_h - pane_h;
    if scroll.is_nan() || !max.is_finite() {
        return 0.0;
    }
    scroll.clamp(0.0, max.max(0.0))
}

/// The summary the view draws for `st`: everything filtered by `st.agent`, except AGENTS, which
/// keeps every agent of the range so another one can be picked, and the selected agent even
/// without usage in the range (with zeros), so the selection never disappears.
///
/// It walks every record: call it when the data, the range or the filter change, and keep the
/// result; `draw_usage` never summarises.
#[must_use]
pub fn view_summary(d: &UsageData, st: &UsageViewState) -> UsageSummary {
    let mut s = summarize(d, st.range, st.agent);
    if let Some(a) = st.agent {
        s.agents = summarize(d, st.range, None).agents;
        // The selected agent keeps its row, with zeros, when it has no usage in the range.
        if a < d.agents.len() && !s.agents.iter().any(|x| x.id == a) {
            s.agents.push(UsageLine {
                id: a,
                ..UsageLine::default()
            });
        }
    }
    s
}
