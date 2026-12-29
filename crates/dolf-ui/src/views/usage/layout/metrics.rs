//! The sizes of the view, in DIPs.

use crate::views::usage::model::Range;

/// Margins and section rhythm.
pub(super) const SIDE: f32 = 24.0;
pub(super) const NARROW_SIDE: f32 = 16.0;
pub(super) const TOP: f32 = 16.0;
pub(super) const BOTTOM: f32 = 14.0;
pub(super) const SECTION_GAP: f32 = 20.0;
pub(super) const CARD_GAP: f32 = 24.0;
pub(super) const KPI_ROW_GAP: f32 = 6.0;
pub(in crate::views::usage) const KPI_COMPACT_H: f32 = 68.0;
pub(super) const COLUMN_GAP: f32 = 14.0;
pub(in crate::views::usage) const KPI_H: f32 = 82.0;
pub(in crate::views::usage) const MODEL_ROW_H: f32 = 30.0;
pub(in crate::views::usage) const AGENT_ROW_H: f32 = 40.0;
/// Most model rows; the rest go into the "N more" row.
pub(in crate::views::usage) const MAX_MODEL_ROWS: usize = 6;
/// From this pane width the KPIs go in one row.
pub(super) const KPI_ROW_MIN_W: f32 = 940.0;
/// From this one, in rows of three and two; below it, of two, two and one.
pub(super) const KPI_TWO_ROWS_MIN_W: f32 = 600.0;
/// From this pane width the middle and bottom rows go side by side.
pub(super) const SIDE_BY_SIDE_MIN_W: f32 = 1024.0;

/// Section label and right-aligned summary.
pub(in crate::views::usage) const HEAD_H: f32 = 16.0;
pub(super) const CHART_HEAD_GAP: f32 = 14.0;
pub(super) const LIST_HEAD_GAP: f32 = 10.0;

/// TOKENS BY DAY: input bars above the baseline, output bars below, day labels.
pub(in crate::views::usage) const TOKENS_IN_H: f32 = 72.0;
pub(in crate::views::usage) const TOKENS_OUT_H: f32 = 41.0;
pub(in crate::views::usage) const TOKENS_LABEL_Y: f32 = TOKENS_IN_H + 1.0 + TOKENS_OUT_H + 7.0;
pub(in crate::views::usage) const TOKENS_BODY_H: f32 = TOKENS_LABEL_Y + 16.0;

/// WHEN THEY WORK: 7 rows of cells, the hour axis and the legend.
pub(in crate::views::usage) const HEAT_CELL_H: f32 = 11.0;
pub(in crate::views::usage) const HEAT_GAP: f32 = 3.0;
pub(in crate::views::usage) const HEAT_AXIS_Y: f32 = 7.0 * HEAT_CELL_H + 6.0 * HEAT_GAP + 6.0;
pub(in crate::views::usage) const HEAT_LEGEND_Y: f32 = HEAT_AXIS_Y + 14.0 + 8.0;
pub(in crate::views::usage) const HEAT_BODY_H: f32 = HEAT_LEGEND_Y + 14.0;

/// MODELS: provider bar, legend, column titles, then the rows.
pub(in crate::views::usage) const PROVIDER_BAR_H: f32 = 4.0;
pub(in crate::views::usage) const PROVIDER_LEGEND_Y: f32 = 14.0;
pub(in crate::views::usage) const MODEL_COLUMNS_Y: f32 = 40.0;
pub(super) const MODEL_ROWS_Y: f32 = 62.0;
/// PLAN LIMITS shares one surface. Each column needs a name, a logo and a percentage.
pub(in crate::views::usage) const LIMIT_PAD: f32 = 14.0;
pub(in crate::views::usage) const LIMIT_GAP: f32 = 36.0;
pub(super) const LIMIT_ROW_H: f32 = 58.0;
pub(in crate::views::usage) const LIMIT_COMPACT_H: f32 = 44.0;
pub(super) const LIMIT_ROW_GAP: f32 = 10.0;
pub(super) const LIMIT_COLUMN_MIN: f32 = 280.0;
/// AGENTS: column titles, then the rows and the hint below them.
pub(in crate::views::usage) const AGENT_ROWS_Y: f32 = 22.0;
pub(super) const AGENT_NOTE_GAP: f32 = 8.0;
pub(super) const AGENT_NOTE_H: f32 = 16.0;

/// Range segments: widths of "7 days", "30 days", "90 days" and "All".
pub(super) const SEGMENT_W: [f32; 4] = [64.0, 72.0, 72.0, 44.0];
pub(super) const SEGMENT_H: f32 = 30.0;
pub(super) const SEGMENT_PAD: f32 = 3.0;
pub(super) const SEGMENT_GAP: f32 = 2.0;
pub(super) const SEGMENTED_W: f32 = SEGMENT_W[0]
    + SEGMENT_W[1]
    + SEGMENT_W[2]
    + SEGMENT_W[3]
    + 3.0 * SEGMENT_GAP
    + 2.0 * SEGMENT_PAD;
pub(super) const SEGMENTED_H: f32 = SEGMENT_H + 2.0 * SEGMENT_PAD;
pub(super) const ESC_W: f32 = 34.0;
pub(super) const ESC_H: f32 = 20.0;
/// Room kept for the title when the controls share its line.
pub(super) const TITLE_MIN_W: f32 = 226.0;
/// Height of the empty-state message and its note.
pub(super) const EMPTY_NOTE_H: f32 = 44.0;
pub(super) const RANGES: [Range; 4] = [Range::Days7, Range::Days30, Range::Days90, Range::All];

/// In compact panes, reclaim enough space for a full seven-day summary.
pub(in crate::views::usage) fn chart_pad(pane_w: f32) -> f32 {
    if pane_w < KPI_TWO_ROWS_MIN_W {
        12.0
    } else {
        16.0
    }
}
