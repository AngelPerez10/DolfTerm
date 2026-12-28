//! Where everything of Agent usage sits, in DIPs, already moved by the scroll offset.

use dolf_render::RectF;

use super::model::{KPIS, Range, UsageData, UsageLine, UsageSummary, summarize};

/// Side margin of the content inside the pane.
const SIDE: f32 = 32.0;
const TOP: f32 = 24.0;
const BOTTOM: f32 = 32.0;
/// Vertical space between blocks.
const SECTION_GAP: f32 = 26.0;
/// Space between KPI cards.
const CARD_GAP: f32 = 16.0;
/// Space between the two columns of the middle and bottom rows.
const COLUMN_GAP: f32 = 36.0;
pub(super) const KPI_H: f32 = 140.0;
pub(super) const MODEL_ROW_H: f32 = 26.0;
pub(super) const AGENT_ROW_H: f32 = 28.0;
/// Most model rows; the rest go into the "N more" row.
pub(super) const MAX_MODEL_ROWS: usize = 6;
/// From this pane width the KPIs go in one row.
const KPI_ROW_MIN_W: f32 = 940.0;
/// From this one, in rows of three and two; below it, of two, two and one.
const KPI_TWO_ROWS_MIN_W: f32 = 600.0;
/// From this pane width the middle and bottom rows go side by side.
const SIDE_BY_SIDE_MIN_W: f32 = 1100.0;

/// Height of a section header line ("TOKENS BY DAY ──── summary").
pub(super) const HEAD_H: f32 = 16.0;
const CHART_HEAD_GAP: f32 = 14.0;
const LIST_HEAD_GAP: f32 = 10.0;

/// TOKENS BY DAY: input bars above the baseline, output bars below, day labels.
pub(super) const TOKENS_IN_H: f32 = 110.0;
pub(super) const TOKENS_OUT_H: f32 = 56.0;
pub(super) const TOKENS_LABEL_Y: f32 = TOKENS_IN_H + 1.0 + TOKENS_OUT_H + 6.0;
const TOKENS_BODY_H: f32 = TOKENS_LABEL_Y + 16.0;

/// WHEN THEY WORK: 7 rows of cells, the hour axis and the legend.
pub(super) const HEAT_CELL_H: f32 = 16.0;
pub(super) const HEAT_GAP: f32 = 3.0;
pub(super) const HEAT_AXIS_Y: f32 = 7.0 * HEAT_CELL_H + 6.0 * HEAT_GAP + 6.0;
pub(super) const HEAT_LEGEND_Y: f32 = HEAT_AXIS_Y + 14.0 + 8.0;
const HEAT_BODY_H: f32 = HEAT_LEGEND_Y + 14.0;

/// MODELS: provider bar, legend, column titles, then the rows.
pub(super) const PROVIDER_BAR_H: f32 = 4.0;
pub(super) const PROVIDER_LEGEND_Y: f32 = 14.0;
pub(super) const MODEL_COLUMNS_Y: f32 = 40.0;
const MODEL_ROWS_Y: f32 = 62.0;
/// PLAN LIMITS: one row per window.
pub(super) const LIMIT_ROW_H: f32 = 26.0;
/// AGENTS: column titles, then the rows and the hint below them.
const AGENT_ROWS_Y: f32 = 20.0;
const AGENT_NOTE_GAP: f32 = 8.0;
const AGENT_NOTE_H: f32 = 16.0;

/// Range segments: widths of "7 days", "30 days", "90 days" and "All".
const SEGMENT_W: [f32; 4] = [64.0, 72.0, 72.0, 44.0];
const SEGMENT_H: f32 = 30.0;
const SEGMENT_PAD: f32 = 3.0;
const SEGMENT_GAP: f32 = 2.0;
const SEGMENTED_W: f32 = SEGMENT_W[0]
    + SEGMENT_W[1]
    + SEGMENT_W[2]
    + SEGMENT_W[3]
    + 3.0 * SEGMENT_GAP
    + 2.0 * SEGMENT_PAD;
const SEGMENTED_H: f32 = SEGMENT_H + 2.0 * SEGMENT_PAD;
const ESC_W: f32 = 34.0;
const ESC_H: f32 = 20.0;
/// Room kept for the title when the controls share its line.
const TITLE_MIN_W: f32 = 160.0;
/// Height of the empty-state message and its note.
const EMPTY_NOTE_H: f32 = 44.0;

const RANGES: [Range; 4] = [Range::Days7, Range::Days30, Range::Days90, Range::All];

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
/// partly or wholly outside `pane`; `draw_usage` skips those.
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

fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}

const ZERO: RectF = RectF {
    x: 0.0,
    y: 0.0,
    w: 0.0,
    h: 0.0,
};

/// Whether `r` has an area and lies wholly inside `pane`; only those are drawn and hit.
pub(super) fn visible(pane: RectF, r: RectF) -> bool {
    r.w > 0.0
        && r.h > 0.0
        && r.x >= pane.x
        && r.y >= pane.y
        && r.x + r.w <= pane.x + pane.w
        && r.y + r.h <= pane.y + pane.h
}

#[allow(clippy::cast_precision_loss)]
fn count(n: usize) -> f32 {
    n as f32
}

/// A section at `(x, y)`, `w` wide, whose body is `body_h` tall `gap` below its header.
fn section(x: f32, y: f32, w: f32, gap: f32, body_h: f32) -> Section {
    Section {
        head: rect(x, y, w, HEAD_H),
        body: rect(x, y + HEAD_H + gap, w, body_h),
    }
}

/// Height of a section with a body of `body_h`.
fn section_h(gap: f32, body_h: f32) -> f32 {
    HEAD_H + gap + body_h
}

/// The two columns of a row: side by side (`Some`) or stacked (`None`).
fn columns(pane_w: f32, x0: f32, cw: f32) -> Option<((f32, f32), (f32, f32))> {
    (pane_w >= SIDE_BY_SIDE_MIN_W).then(|| {
        let lw = ((cw - COLUMN_GAP) * 1.35 / 2.35).max(0.0);
        let rw = (cw - COLUMN_GAP - lw).max(0.0);
        ((x0, lw), (x0 + lw + COLUMN_GAP, rw))
    })
}

impl UsageLayout {
    /// Places the view in `pane` for the summary `s`, moved up by `st.scroll`.
    #[must_use]
    #[allow(clippy::too_many_lines)]
    pub fn compute(pane: RectF, s: &UsageSummary, st: &UsageViewState) -> UsageLayout {
        let pane = RectF {
            x: if pane.x.is_finite() { pane.x } else { 0.0 },
            y: if pane.y.is_finite() { pane.y } else { 0.0 },
            w: if pane.w.is_finite() {
                pane.w.max(0.0)
            } else {
                0.0
            },
            h: if pane.h.is_finite() {
                pane.h.max(0.0)
            } else {
                0.0
            },
        };
        let scroll = if st.scroll.is_finite() {
            st.scroll
        } else {
            0.0
        };
        let x0 = pane.x + SIDE;
        let cw = (pane.w - 2.0 * SIDE).max(0.0);
        let top = pane.y - scroll;
        let mut y = top + TOP;

        // Header: title and range on the left; segmented and esc on the right, or on a line of
        // their own (esc then next to the title) when the pane is narrow.
        let ctrl_w = SEGMENTED_W + 12.0 + ESC_W;
        let inline = cw >= ctrl_w + TITLE_MIN_W;
        let (title_w, ctrl_y, seg_x, esc) = if inline {
            let seg_x = x0 + cw - ctrl_w;
            (
                cw - ctrl_w - 12.0,
                y + 2.0,
                seg_x,
                rect(
                    seg_x + SEGMENTED_W + 12.0,
                    y + 2.0 + (SEGMENTED_H - ESC_H) / 2.0,
                    ESC_W,
                    ESC_H,
                ),
            )
        } else if cw >= ESC_W {
            (
                (cw - ESC_W - 12.0).max(0.0),
                y + 48.0,
                x0,
                rect(x0 + cw - ESC_W, y, ESC_W, ESC_H),
            )
        } else {
            (cw, y + 48.0, x0, ZERO)
        };
        let title = rect(x0, y, title_w, 20.0);
        let subtitle = rect(x0, y + 22.0, title_w, 18.0);
        let seg_fits = SEGMENTED_W <= cw;
        let segmented = if seg_fits {
            rect(seg_x, ctrl_y, SEGMENTED_W, SEGMENTED_H)
        } else {
            ZERO
        };
        let mut sx = segmented.x + SEGMENT_PAD;
        let segments = std::array::from_fn(|i| {
            let r = if seg_fits {
                rect(sx, ctrl_y + SEGMENT_PAD, SEGMENT_W[i], SEGMENT_H)
            } else {
                ZERO
            };
            sx += SEGMENT_W[i] + SEGMENT_GAP;
            (RANGES[i], r)
        });
        y = if inline {
            y + 44.0
        } else if seg_fits {
            ctrl_y + SEGMENTED_H
        } else {
            y + 40.0
        };
        y += SECTION_GAP;

        let empty_note = if st.empty {
            let r = rect(x0, y, cw, EMPTY_NOTE_H);
            y += EMPTY_NOTE_H + SECTION_GAP;
            r
        } else {
            ZERO
        };

        // KPI cards: the ones of each row fill its width.
        let rows: &[usize] = if pane.w >= KPI_ROW_MIN_W {
            &[KPIS]
        } else if pane.w >= KPI_TWO_ROWS_MIN_W {
            &[3, 2]
        } else {
            &[2, 2, 1]
        };
        let mut kpis = [ZERO; KPIS];
        let mut cards = kpis.iter_mut();
        for &cols in rows {
            let card_w = ((cw - CARD_GAP * count(cols - 1)) / count(cols)).max(0.0);
            for (i, card) in cards.by_ref().take(cols).enumerate() {
                *card = rect(x0 + count(i) * (card_w + CARD_GAP), y, card_w, KPI_H);
            }
            y += KPI_H + CARD_GAP;
        }
        y += SECTION_GAP - CARD_GAP;

        // PLAN LIMITS, only when an agent told one.
        let limit_lines = if st.empty { 0 } else { s.limits.len() };
        let (limits, limit_rows) = if limit_lines == 0 {
            let none = Section {
                head: ZERO,
                body: ZERO,
            };
            (none, Vec::new())
        } else {
            let body_h = count(limit_lines) * LIMIT_ROW_H;
            let sec = section(x0, y, cw, LIST_HEAD_GAP, body_h);
            y += section_h(LIST_HEAD_GAP, body_h) + SECTION_GAP;
            let row = |i: usize| {
                let top = sec.body.y + count(i) * LIMIT_ROW_H;
                rect(x0, top, cw, LIMIT_ROW_H)
            };
            let rows = s.limits.iter().enumerate().map(|(i, &l)| (l, row(i)));
            (sec, rows.collect())
        };

        // Middle row: TOKENS BY DAY and WHEN THEY WORK.
        let (tokens, heat) = if let Some(((lx, lw), (rx, rw))) = columns(pane.w, x0, cw) {
            let t = section(lx, y, lw, CHART_HEAD_GAP, TOKENS_BODY_H);
            let h = section(rx, y, rw, CHART_HEAD_GAP, HEAT_BODY_H);
            y += section_h(CHART_HEAD_GAP, TOKENS_BODY_H.max(HEAT_BODY_H)) + SECTION_GAP;
            (t, h)
        } else {
            let t = section(x0, y, cw, CHART_HEAD_GAP, TOKENS_BODY_H);
            y += section_h(CHART_HEAD_GAP, TOKENS_BODY_H) + SECTION_GAP;
            let h = section(x0, y, cw, CHART_HEAD_GAP, HEAT_BODY_H);
            y += section_h(CHART_HEAD_GAP, HEAT_BODY_H) + SECTION_GAP;
            (t, h)
        };

        // Bottom row: MODELS and AGENTS. With no data each list keeps one skeleton row.
        let shown_models = if st.empty {
            0
        } else {
            s.models.len().min(MAX_MODEL_ROWS)
        };
        let has_more = !st.empty && s.models.len() > MAX_MODEL_ROWS;
        let model_lines = shown_models + usize::from(has_more) + usize::from(shown_models == 0);
        let models_body_h = MODEL_ROWS_Y + count(model_lines) * MODEL_ROW_H;
        let shown_agents = if st.empty { 0 } else { s.agents.len() };
        let agent_lines = shown_agents.max(1);
        let agents_body_h =
            AGENT_ROWS_Y + count(agent_lines) * AGENT_ROW_H + AGENT_NOTE_GAP + AGENT_NOTE_H;
        let (models, agents) = if let Some(((lx, lw), (rx, rw))) = columns(pane.w, x0, cw) {
            let m = section(lx, y, lw, LIST_HEAD_GAP, models_body_h);
            let a = section(rx, y, rw, LIST_HEAD_GAP, agents_body_h);
            y += section_h(LIST_HEAD_GAP, models_body_h.max(agents_body_h));
            (m, a)
        } else {
            let m = section(x0, y, cw, LIST_HEAD_GAP, models_body_h);
            y += section_h(LIST_HEAD_GAP, models_body_h) + SECTION_GAP;
            let a = section(x0, y, cw, LIST_HEAD_GAP, agents_body_h);
            y += section_h(LIST_HEAD_GAP, agents_body_h);
            (m, a)
        };
        let mb = models.body;
        let model_row = |i: usize| {
            rect(
                mb.x,
                mb.y + MODEL_ROWS_Y + count(i) * MODEL_ROW_H,
                mb.w,
                MODEL_ROW_H,
            )
        };
        let model_rows = s
            .models
            .iter()
            .take(shown_models)
            .enumerate()
            .map(|(i, m)| (m.id, model_row(i)))
            .collect();
        let more = if has_more {
            model_row(shown_models)
        } else {
            ZERO
        };
        let ab = agents.body;
        let agent_rows = s
            .agents
            .iter()
            .take(shown_agents)
            .enumerate()
            .map(|(i, a)| {
                (
                    a.id,
                    rect(
                        ab.x,
                        ab.y + AGENT_ROWS_Y + count(i) * AGENT_ROW_H,
                        ab.w,
                        AGENT_ROW_H,
                    ),
                )
            })
            .collect();
        let agent_note = rect(
            ab.x,
            ab.y + AGENT_ROWS_Y + count(agent_lines) * AGENT_ROW_H + AGENT_NOTE_GAP,
            ab.w,
            AGENT_NOTE_H,
        );

        UsageLayout {
            pane,
            content_h: (y - top + BOTTOM).max(0.0),
            title,
            subtitle,
            segmented,
            segments,
            esc,
            empty_note,
            kpis,
            limits,
            limit_rows,
            tokens,
            heat,
            models,
            model_rows,
            more,
            agents,
            agent_rows,
            agent_note,
        }
    }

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
