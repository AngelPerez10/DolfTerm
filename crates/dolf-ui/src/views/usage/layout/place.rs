//! Placing the blocks of the view, top to bottom.

use dolf_render::RectF;

use super::metrics::{
    AGENT_NOTE_GAP, AGENT_NOTE_H, AGENT_ROW_H, AGENT_ROWS_Y, BOTTOM, CARD_GAP, CHART_HEAD_GAP,
    COLUMN_GAP, EMPTY_NOTE_H, ESC_H, ESC_W, HEAD_H, HEAT_BODY_H, KPI_COMPACT_H, KPI_H, KPI_ROW_GAP,
    KPI_ROW_MIN_W, KPI_TWO_ROWS_MIN_W, LIMIT_COLUMN_MIN, LIMIT_COMPACT_H, LIMIT_GAP, LIMIT_ROW_GAP,
    LIMIT_ROW_H, LIST_HEAD_GAP, MAX_MODEL_ROWS, MODEL_ROW_H, MODEL_ROWS_Y, NARROW_SIDE,
    PROVIDER_LEGEND_Y, RANGES, SECTION_GAP, SEGMENT_GAP, SEGMENT_H, SEGMENT_PAD, SEGMENT_W,
    SEGMENTED_H, SEGMENTED_W, SIDE, SIDE_BY_SIDE_MIN_W, TITLE_MIN_W, TOKENS_BODY_H, TOP,
    section_pad,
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
    fn gap(&self) -> f32 {
        if self.pane_w < KPI_TWO_ROWS_MIN_W {
            12.0
        } else {
            SECTION_GAP
        }
    }

    /// Both columns use the same outer edges for headings, plots and table rows.
    fn pair(&mut self, gap: f32, heights: (f32, f32), pad: f32) -> (Section, Section) {
        let place = |x: f32, y: f32, w: f32, h| section((x, w), y + pad, gap, h);
        let height = |h| section_h(gap, h) + 2.0 * pad;
        if self.pane_w >= SIDE_BY_SIDE_MIN_W {
            let width = self.w - COLUMN_GAP;
            let left_w = (width * 0.552).round();
            let right_x = self.x + left_w + COLUMN_GAP;
            let left = place(self.x, self.y, left_w, heights.0);
            let right = place(right_x, self.y, width - left_w, heights.1);
            self.y += height(heights.0.max(heights.1));
            return (left, right);
        }
        let first = place(self.x, self.y, self.w, heights.0);
        // The stacked plots share a surface, so only its outside edges need padding.
        self.y += section_h(gap, heights.0) + self.gap().max(2.0 * pad);
        let second = place(self.x, self.y, self.w, heights.1);
        self.y += height(heights.1);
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
            let esc_y = y + 5.0 + (SEGMENTED_H - ESC_H) / 2.0;
            let esc = rect(left + SEGMENTED_W + 12.0, esc_y, ESC_W, ESC_H);
            (w - controls_w - 12.0, y + 5.0, left, esc)
        } else if w >= ESC_W {
            let esc = rect(x + w - ESC_W, y, ESC_W, ESC_H);
            ((w - ESC_W - 12.0).max(0.0), y + 52.0, x, esc)
        } else {
            (w, y + 52.0, x, ZERO)
        };
        let fits = SEGMENTED_W <= w;
        let segmented = if fits {
            let width = if inline { SEGMENTED_W } else { w };
            rect(segments_x, controls_y, width, SEGMENTED_H)
        } else {
            ZERO
        };
        self.y = if inline {
            y + 46.0
        } else if fits {
            controls_y + SEGMENTED_H
        } else {
            y + 45.0
        };
        self.y += self.gap();
        Header {
            title: rect(x, y, title_w, 26.0),
            subtitle: rect(x, y + 27.0, title_w, 18.0),
            segmented,
            segments: segments(segmented),
            esc,
        }
    }

    fn empty_note(&mut self, empty: bool) -> RectF {
        if !empty {
            return ZERO;
        }
        let height = if self.w < 384.0 {
            EMPTY_NOTE_H + 18.0
        } else {
            EMPTY_NOTE_H
        };
        let note = rect(self.x, self.y, self.w, height);
        self.y += note.h + self.gap();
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
        // Very narrow columns need a dedicated comparison line under every value.
        let height = if self.w < 288.0 {
            KPI_COMPACT_H + 22.0
        } else if self.pane_w < KPI_TWO_ROWS_MIN_W {
            KPI_COMPACT_H
        } else {
            KPI_H
        };
        let mut kpis = [ZERO; KPIS];
        let mut cards = kpis.iter_mut();
        for &cols in rows {
            let card_w = ((self.w - CARD_GAP * count(cols - 1)) / count(cols)).max(0.0);
            for (i, card) in cards.by_ref().take(cols).enumerate() {
                let x = self.x + count(i) * (card_w + CARD_GAP);
                *card = rect(x, self.y, card_w, height);
            }
            self.y += height + KPI_ROW_GAP;
        }
        self.y += self.gap() - KPI_ROW_GAP;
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
        let width = self.w;
        let total = shown.len().max(1);
        // Choose the fewest rows, then balance them (e.g. 2 + 2 rather than 3 + 1).
        // Three windows can share a single line at the five-metric breakpoint.
        let minimum = if total == 3 {
            (KPI_ROW_MIN_W - 2.0 * (SIDE + LIMIT_GAP)) / 3.0
        } else {
            LIMIT_COLUMN_MIN
        };
        let capacity = (1..=4)
            .rev()
            .find(|&n| count(n) * minimum + count(n - 1) * LIMIT_GAP <= width)
            .unwrap_or(1);
        let rows = total.div_ceil(capacity);
        let cols = total.div_ceil(rows);
        let cell_w = (width - count(cols - 1) * LIMIT_GAP) / count(cols);
        let cell_h = if cols == 1 && self.pane_w < KPI_TWO_ROWS_MIN_W {
            LIMIT_COMPACT_H
        } else {
            LIMIT_ROW_H
        };
        let row_gap = if cell_h < LIMIT_ROW_H {
            8.0
        } else {
            LIMIT_ROW_GAP
        };
        let body_h = if shown.is_empty() {
            20.0
        } else {
            count(rows) * cell_h + count(rows - 1) * row_gap
        };
        let pad = section_pad(self.pane_w);
        let limits = section((self.x, width), self.y + pad, 12.0, body_h);
        self.y += 2.0 * pad + section_h(12.0, body_h) + self.gap();
        let cells = shown.iter().enumerate().map(|(i, &limit)| {
            let x = limits.body.x + count(i % cols) * (cell_w + LIMIT_GAP);
            let y = limits.body.y + count(i / cols) * (cell_h + row_gap);
            (limit, rect(x, y, cell_w, cell_h))
        });
        (limits, cells.collect())
    }

    /// TOKENS BY DAY and WHEN THEY WORK.
    fn charts(&mut self) -> (Section, Section) {
        // Increase all seven weekday rows together on large displays.
        let extra = ((self.pane_w - 1280.0) / 56.0).floor().clamp(0.0, 8.0) * 7.0;
        // On the narrowest panes the daily summary needs a second line above the plot.
        let wrap = if self.w < 336.0 { 20.0 } else { 0.0 };
        let (mut tokens, heat) = self.pair(
            CHART_HEAD_GAP,
            (TOKENS_BODY_H + extra + wrap, HEAT_BODY_H + extra),
            section_pad(self.pane_w),
        );
        tokens.head.h += wrap;
        tokens.body.y += wrap;
        tokens.body.h -= wrap;
        self.y += self.gap();
        (tokens, heat)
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
        let paired = self.pane_w >= SIDE_BY_SIDE_MIN_W;
        let heights = (
            MODEL_ROWS_Y + count(model_lines) * MODEL_ROW_H,
            if paired {
                MODEL_ROWS_Y + agents_h
            } else {
                AGENT_ROWS_Y + agents_h + AGENT_NOTE_GAP + AGENT_NOTE_H
            },
        );
        let (models, mut agents) = self.pair(LIST_HEAD_GAP, heights, 0.0);

        let body = models.body;
        let model_row = |i: usize| {
            let y = body.y + MODEL_ROWS_Y + count(i) * MODEL_ROW_H;
            rect(body.x, y, body.w, MODEL_ROW_H)
        };
        let model_rows = s.models.iter().take(shown).enumerate();
        let model_rows = model_rows.map(|(i, m)| (m.id, model_row(i))).collect();

        // The filtering hint shares the provider legend's line on wide panes.
        let note_y = if paired {
            let y = agents.body.y + PROVIDER_LEGEND_Y;
            agents.body.y += MODEL_ROWS_Y - AGENT_ROWS_Y;
            agents.body.h -= MODEL_ROWS_Y - AGENT_ROWS_Y;
            y
        } else {
            agents.body.y + AGENT_ROWS_Y + agents_h + AGENT_NOTE_GAP
        };
        let body = agents.body;
        let agent_row = |i: usize| {
            let y = body.y + AGENT_ROWS_Y + count(i) * AGENT_ROW_H;
            rect(body.x, y, body.w, AGENT_ROW_H)
        };
        let agent_rows = s.agents.iter().take(all_agents).enumerate();
        let agent_rows = agent_rows.map(|(i, a)| (a.id, agent_row(i))).collect();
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
        let width = SEGMENT_W[i] + (control.w - SEGMENTED_W).max(0.0) / 4.0;
        let r = if control.w > 0.0 {
            rect(x, control.y + SEGMENT_PAD, width, SEGMENT_H)
        } else {
            ZERO
        };
        x += width + SEGMENT_GAP;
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
        let side = if pane.w < KPI_TWO_ROWS_MIN_W {
            NARROW_SIDE
        } else {
            SIDE
        };
        let mut flow = Flow {
            pane_w: pane.w,
            x: pane.x + side,
            w: (pane.w - 2.0 * side).max(0.0),
            y: top + TOP,
        };
        let header = flow.header();
        let empty_note = flow.empty_note(st.empty);
        let shown_limits: &[usize] = if st.empty { &[] } else { &s.limits };
        let placeholder = st.agent.is_none() && matches!(st.source, super::UsageSource::Read(_));
        let (limits, limit_rows) = flow.limits(shown_limits, placeholder);
        let kpis = flow.kpis();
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
