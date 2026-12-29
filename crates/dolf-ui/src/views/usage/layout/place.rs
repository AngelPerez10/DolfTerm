//! Placing the blocks of the view, top to bottom.

use dolf_render::RectF;

use super::metrics::{
    AGENT_NOTE_GAP, AGENT_NOTE_H, AGENT_ROW_H, AGENT_ROWS_Y, BOTTOM, CARD_GAP, CHART_HEAD_GAP,
    COLUMN_GAP, EMPTY_NOTE_H, ESC_H, ESC_W, HEAD_H, HEAT_BODY_H, KPI_H, KPI_ROW_MIN_W,
    KPI_TWO_ROWS_MIN_W, LIMIT_ROW_H, LIST_HEAD_GAP, MAX_MODEL_ROWS, MODEL_ROW_H, MODEL_ROWS_Y,
    RANGES, SECTION_GAP, SEGMENT_GAP, SEGMENT_H, SEGMENT_PAD, SEGMENT_W, SEGMENTED_H, SEGMENTED_W,
    SIDE, SIDE_BY_SIDE_MIN_W, TITLE_MIN_W, TOKENS_BODY_H, TOP,
};
use super::{Section, UsageLayout, UsageViewState};
use crate::views::usage::model::{KPIS, Range, UsageSummary};

const ZERO: RectF = RectF {
    x: 0.0,
    y: 0.0,
    w: 0.0,
    h: 0.0,
};

fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}

#[allow(clippy::cast_precision_loss)]
fn count(n: usize) -> f32 {
    n as f32
}

fn finite(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// A section at `(x, y)`, `w` wide, whose body is `body_h` tall `gap` below its header.
fn section((x, w): (f32, f32), y: f32, gap: f32, body_h: f32) -> Section {
    Section {
        head: rect(x, y, w, HEAD_H),
        body: rect(x, y + HEAD_H + gap, w, body_h),
    }
}

/// Height of a section with a body of `body_h`.
fn section_h(gap: f32, body_h: f32) -> f32 {
    HEAD_H + gap + body_h
}

/// The header: title and range on the left, the controls on the right.
struct Header {
    title: RectF,
    subtitle: RectF,
    segmented: RectF,
    segments: [(Range, RectF); 4],
    esc: RectF,
}

struct Models {
    section: Section,
    rows: Vec<(usize, RectF)>,
    more: RectF,
}

struct Agents {
    section: Section,
    rows: Vec<(usize, RectF)>,
    note: RectF,
}

/// The content column and how far down it is filled.
struct Flow {
    pane_w: f32,
    /// Left edge and width of the content.
    x: f32,
    w: f32,
    y: f32,
}

impl Flow {
    /// Two sections: side by side in a wide pane, one below the other otherwise. Leaves `y`
    /// right below them.
    fn pair(&mut self, gap: f32, heights: (f32, f32)) -> (Section, Section) {
        if self.pane_w >= SIDE_BY_SIDE_MIN_W {
            let left_w = ((self.w - COLUMN_GAP) * 1.35 / 2.35).max(0.0);
            let right_w = (self.w - COLUMN_GAP - left_w).max(0.0);
            let right_x = self.x + left_w + COLUMN_GAP;
            let left = section((self.x, left_w), self.y, gap, heights.0);
            let right = section((right_x, right_w), self.y, gap, heights.1);
            self.y += section_h(gap, heights.0.max(heights.1));
            return (left, right);
        }
        let first = section((self.x, self.w), self.y, gap, heights.0);
        self.y += section_h(gap, heights.0) + SECTION_GAP;
        let second = section((self.x, self.w), self.y, gap, heights.1);
        self.y += section_h(gap, heights.1);
        (first, second)
    }

    /// The controls go right of the title, or on a line of their own (esc then next to the
    /// title) when the pane is narrow.
    fn header(&mut self) -> Header {
        let (x, y, w) = (self.x, self.y, self.w);
        let controls_w = SEGMENTED_W + 12.0 + ESC_W;
        let inline = w >= controls_w + TITLE_MIN_W;
        let (title_w, controls_y, segments_x, esc) = if inline {
            let left = x + w - controls_w;
            let esc_y = y + 2.0 + (SEGMENTED_H - ESC_H) / 2.0;
            let esc = rect(left + SEGMENTED_W + 12.0, esc_y, ESC_W, ESC_H);
            (w - controls_w - 12.0, y + 2.0, left, esc)
        } else if w >= ESC_W {
            let esc = rect(x + w - ESC_W, y, ESC_W, ESC_H);
            ((w - ESC_W - 12.0).max(0.0), y + 48.0, x, esc)
        } else {
            (w, y + 48.0, x, ZERO)
        };
        let fits = SEGMENTED_W <= w;
        let segmented = if fits {
            rect(segments_x, controls_y, SEGMENTED_W, SEGMENTED_H)
        } else {
            ZERO
        };
        self.y = if inline {
            y + 44.0
        } else if fits {
            controls_y + SEGMENTED_H
        } else {
            y + 40.0
        };
        self.y += SECTION_GAP;
        Header {
            title: rect(x, y, title_w, 20.0),
            subtitle: rect(x, y + 22.0, title_w, 18.0),
            segmented,
            segments: segments(segmented),
            esc,
        }
    }

    fn empty_note(&mut self, empty: bool) -> RectF {
        if !empty {
            return ZERO;
        }
        let note = rect(self.x, self.y, self.w, EMPTY_NOTE_H);
        self.y += EMPTY_NOTE_H + SECTION_GAP;
        note
    }

    /// The KPI cards: the ones of each row fill its width.
    fn kpis(&mut self) -> [RectF; KPIS] {
        let rows: &[usize] = if self.pane_w >= KPI_ROW_MIN_W {
            &[KPIS]
        } else if self.pane_w >= KPI_TWO_ROWS_MIN_W {
            &[3, 2]
        } else {
            &[2, 2, 1]
        };
        let mut kpis = [ZERO; KPIS];
        let mut cards = kpis.iter_mut();
        for &cols in rows {
            let card_w = ((self.w - CARD_GAP * count(cols - 1)) / count(cols)).max(0.0);
            for (i, card) in cards.by_ref().take(cols).enumerate() {
                let x = self.x + count(i) * (card_w + CARD_GAP);
                *card = rect(x, self.y, card_w, KPI_H);
            }
            self.y += KPI_H + CARD_GAP;
        }
        self.y += SECTION_GAP - CARD_GAP;
        kpis
    }

    /// Keep the unfiltered plan section even before the first quota is available.
    fn limits(&mut self, shown: &[usize], placeholder: bool) -> (Section, Vec<(usize, RectF)>) {
        if shown.is_empty() && !placeholder {
            let none = Section {
                head: ZERO,
                body: ZERO,
            };
            return (none, Vec::new());
        }
        let body_h = count(shown.len().max(1)) * LIMIT_ROW_H;
        let limits = section((self.x, self.w), self.y, LIST_HEAD_GAP, body_h);
        self.y += section_h(LIST_HEAD_GAP, body_h) + SECTION_GAP;
        let rows = shown.iter().enumerate().map(|(i, &limit)| {
            let y = limits.body.y + count(i) * LIMIT_ROW_H;
            (limit, rect(self.x, y, self.w, LIMIT_ROW_H))
        });
        (limits, rows.collect())
    }

    /// TOKENS BY DAY and WHEN THEY WORK.
    fn charts(&mut self) -> (Section, Section) {
        let charts = self.pair(CHART_HEAD_GAP, (TOKENS_BODY_H, HEAT_BODY_H));
        self.y += SECTION_GAP;
        charts
    }

    /// MODELS and AGENTS. With no data each list keeps one skeleton row.
    fn lists(&mut self, s: &UsageSummary, empty: bool) -> (Models, Agents) {
        let (all_models, all_agents) = if empty {
            (0, 0)
        } else {
            (s.models.len(), s.agents.len())
        };
        let shown = all_models.min(MAX_MODEL_ROWS);
        let has_more = all_models > shown;
        let model_lines = (shown + usize::from(has_more)).max(1);
        let agents_h = count(all_agents.max(1)) * AGENT_ROW_H;
        let heights = (
            MODEL_ROWS_Y + count(model_lines) * MODEL_ROW_H,
            AGENT_ROWS_Y + agents_h + AGENT_NOTE_GAP + AGENT_NOTE_H,
        );
        let (models, agents) = self.pair(LIST_HEAD_GAP, heights);

        let body = models.body;
        let model_row = |i: usize| {
            let y = body.y + MODEL_ROWS_Y + count(i) * MODEL_ROW_H;
            rect(body.x, y, body.w, MODEL_ROW_H)
        };
        let model_rows = s.models.iter().take(shown).enumerate();
        let model_rows = model_rows.map(|(i, m)| (m.id, model_row(i))).collect();

        let body = agents.body;
        let agent_row = |i: usize| {
            let y = body.y + AGENT_ROWS_Y + count(i) * AGENT_ROW_H;
            rect(body.x, y, body.w, AGENT_ROW_H)
        };
        let agent_rows = s.agents.iter().take(all_agents).enumerate();
        let agent_rows = agent_rows.map(|(i, a)| (a.id, agent_row(i))).collect();
        let note_y = body.y + AGENT_ROWS_Y + agents_h + AGENT_NOTE_GAP;
        (
            Models {
                section: models,
                rows: model_rows,
                more: if has_more { model_row(shown) } else { ZERO },
            },
            Agents {
                section: agents,
                rows: agent_rows,
                note: rect(body.x, note_y, body.w, AGENT_NOTE_H),
            },
        )
    }
}

/// The range segments inside their control; zero-sized when it is.
fn segments(control: RectF) -> [(Range, RectF); 4] {
    let mut x = control.x + SEGMENT_PAD;
    std::array::from_fn(|i| {
        let r = if control.w > 0.0 {
            rect(x, control.y + SEGMENT_PAD, SEGMENT_W[i], SEGMENT_H)
        } else {
            ZERO
        };
        x += SEGMENT_W[i] + SEGMENT_GAP;
        (RANGES[i], r)
    })
}

impl UsageLayout {
    /// Places the view in `pane` for the summary `s`, moved up by `st.scroll`.
    #[must_use]
    pub fn compute(pane: RectF, s: &UsageSummary, st: &UsageViewState) -> UsageLayout {
        let pane = rect(
            finite(pane.x),
            finite(pane.y),
            finite(pane.w).max(0.0),
            finite(pane.h).max(0.0),
        );
        let top = pane.y - finite(st.scroll);
        let mut flow = Flow {
            pane_w: pane.w,
            x: pane.x + SIDE,
            w: (pane.w - 2.0 * SIDE).max(0.0),
            y: top + TOP,
        };
        let header = flow.header();
        let empty_note = flow.empty_note(st.empty);
        let shown_limits: &[usize] = if st.empty { &[] } else { &s.limits };
        let placeholder = st.agent.is_none() && matches!(st.source, super::UsageSource::Read(_));
        // Keep limits above the fold when three rows of cards or an empty
        // history would otherwise bury the only current account information.
        let limits_first = st.empty || s.turns == 0 || pane.w < KPI_TWO_ROWS_MIN_W;
        let (kpis, (limits, limit_rows)) = if limits_first {
            let limits = flow.limits(shown_limits, placeholder);
            (flow.kpis(), limits)
        } else {
            (flow.kpis(), flow.limits(shown_limits, placeholder))
        };
        let (tokens, heat) = flow.charts();
        let (models, agents) = flow.lists(s, st.empty);
        UsageLayout {
            pane,
            content_h: (flow.y - top + BOTTOM).max(0.0),
            title: header.title,
            subtitle: header.subtitle,
            segmented: header.segmented,
            segments: header.segments,
            esc: header.esc,
            empty_note,
            kpis,
            limits,
            limit_rows,
            tokens,
            heat,
            models: models.section,
            model_rows: models.rows,
            more: models.more,
            agents: agents.section,
            agent_rows: agents.rows,
            agent_note: agents.note,
        }
    }
}
