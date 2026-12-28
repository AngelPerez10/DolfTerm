//! Drawing of Agent usage onto a `Canvas`. Nothing is drawn outside the pane: an element that
//! crosses its edge is skipped whole, and every call goes through [`Clip`] as a last guard.

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use super::format::{format_cost, format_count, format_delta, format_duration, format_tokens};
use super::layout::{
    AGENT_ROW_H, HEAD_H, HEAT_AXIS_Y, HEAT_CELL_H, HEAT_GAP, HEAT_LEGEND_Y, MODEL_COLUMNS_Y,
    MODEL_ROW_H, PROVIDER_BAR_H, PROVIDER_LEGEND_Y, Section, TOKENS_IN_H, TOKENS_LABEL_Y,
    TOKENS_OUT_H, UsageHit, UsageLayout, UsageSource, UsageViewState, visible,
};
use super::model::{Cost, KPIS, Provider, Range, UsageData, UsageSummary};
use crate::chrome::theme::{
    AGENT_BAR, CARD_BG, CARD_STROKE, CHIP_BORDER, DELTA_BG, DELTA_FG, HEAT, INPUT_BAR, LIMIT_HIGH,
    MINI_BAR, OUTPUT_BAR, PROVIDER_ANTHROPIC, PROVIDER_GOOGLE, PROVIDER_OPENAI, PROVIDER_OTHER,
    ROW_HOVER, SEARCH_BORDER, SURFACE_1, SURFACE_2, SURFACE_3, TEXT, TEXT_SECONDARY, TOOLTIP_BG,
    TOOLTIP_STROKE,
};

const DASH: &str = "\u{2014}";
const CARD_RADIUS: f32 = 10.0;
const TOOLTIP_RADIUS: f32 = 8.0;
const ROW_RADIUS: f32 = 6.0;
/// Width of the scale column left of TOKENS BY DAY.
const TOKENS_AXIS_W: f32 = 60.0;
const TOKENS_AXIS_GAP: f32 = 16.0;
/// Width of the weekday letters left of the heat map.
const HEAT_LABEL_W: f32 = 17.0;
const LEGEND_SQUARE: f32 = 10.0;
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const DAY_LETTERS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];

fn rect(x: f32, y: f32, w: f32, h: f32) -> RectF {
    RectF { x, y, w, h }
}

/// A canvas that drops every call not wholly inside `pane`: nothing is ever drawn outside it.
///
/// Dropping what crosses the top or bottom edge is intended (scrolling). Anything else it drops
/// is a layout error, counted in `misplaced` so the tests catch it: an element with an area
/// that lies within the pane's height but sticks out at a side, or one with a NaN.
struct Clip<'a> {
    c: &'a mut dyn Canvas,
    pane: RectF,
    misplaced: usize,
}

impl Clip<'_> {
    fn point_inside(&self, p: (f32, f32)) -> bool {
        p.0 >= self.pane.x
            && p.1 >= self.pane.y
            && p.0 <= self.pane.x + self.pane.w
            && p.1 <= self.pane.y + self.pane.h
    }

    fn in_band(&self, y: f32) -> bool {
        y >= self.pane.y && y <= self.pane.y + self.pane.h
    }

    /// Whether `r` may be drawn; a drop not caused by the scroll is counted as misplaced.
    fn admit(&mut self, r: RectF) -> bool {
        if visible(self.pane, r) {
            return true;
        }
        let nan = [r.x, r.y, r.w, r.h].iter().any(|v| v.is_nan());
        let sideways = r.w > 0.0 && r.h > 0.0 && self.in_band(r.y) && self.in_band(r.y + r.h);
        if nan || sideways {
            self.misplaced += 1;
        }
        false
    }

    /// As [`Clip::admit`], for a line.
    fn admit_line(&mut self, from: (f32, f32), to: (f32, f32)) -> bool {
        if self.point_inside(from) && self.point_inside(to) {
            return true;
        }
        let nan = [from.0, from.1, to.0, to.1].iter().any(|v| v.is_nan());
        if nan || (self.in_band(from.1) && self.in_band(to.1)) {
            self.misplaced += 1;
        }
        false
    }
}

impl Canvas for Clip<'_> {
    fn fill_rect(&mut self, r: RectF, c: Color) {
        if self.admit(r) {
            self.c.fill_rect(r, c);
        }
    }

    fn fill_round_rect(&mut self, r: RectF, radius: f32, c: Color) {
        if self.admit(r) {
            self.c.fill_round_rect(r, radius, c);
        }
    }

    fn stroke_round_rect(&mut self, r: RectF, radius: f32, width: f32, c: Color) {
        if self.admit(r) {
            self.c.stroke_round_rect(r, radius, width, c);
        }
    }

    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, c: Color) {
        if self.admit_line(from, to) {
            self.c.line(from, to, width, c);
        }
    }

    fn text(&mut self, r: RectF, s: &str, style: TextStyle, c: Color, align: Align) -> f32 {
        if self.admit(r) {
            self.c.text(r, s, style, c, align)
        } else {
            0.0
        }
    }

    fn measure(&mut self, s: &str, style: TextStyle) -> f32 {
        self.c.measure(s, style)
    }

    fn logo(&mut self, id: LogoId, r: RectF) {
        if self.admit(r) {
            self.c.logo(id, r);
        }
    }

    fn scale(&self) -> f32 {
        self.c.scale()
    }
}

/// `v / max` in `0..=1`; 0 when `max` is 0.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn ratio(v: u64, max: u64) -> f32 {
    if max == 0 {
        0.0
    } else {
        (v as f64 / max as f64).clamp(0.0, 1.0) as f32
    }
}

#[allow(clippy::cast_precision_loss)]
fn count(n: usize) -> f32 {
    n as f32
}

fn range_label(r: Range) -> &'static str {
    match r {
        Range::Days7 => "Last 7 days",
        Range::Days30 => "Last 30 days",
        Range::Days90 => "Last 90 days",
        Range::All => "All time",
    }
}

fn segment_label(r: Range) -> &'static str {
    match r {
        Range::Days7 => "7 days",
        Range::Days30 => "30 days",
        Range::Days90 => "90 days",
        Range::All => "All",
    }
}

fn provider_name(p: Provider) -> &'static str {
    match p {
        Provider::Anthropic => "Anthropic",
        Provider::OpenAi => "OpenAI",
        Provider::Google => "Google",
        Provider::Other => "Other",
    }
}

fn provider_color(p: Provider) -> Color {
    match p {
        Provider::Anthropic => PROVIDER_ANTHROPIC,
        Provider::OpenAi => PROVIDER_OPENAI,
        Provider::Google => PROVIDER_GOOGLE,
        Provider::Other => PROVIDER_OTHER,
    }
}

fn provider_logo(p: Provider) -> Option<LogoId> {
    match p {
        Provider::Anthropic => Some(LogoId::Claude),
        Provider::OpenAi => Some(LogoId::OpenAi),
        Provider::Google => Some(LogoId::Gemini),
        Provider::Other => None,
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!(
            "{} {many}",
            format_count(u64::try_from(n).unwrap_or(u64::MAX))
        )
    }
}

fn lit(st: &UsageViewState, h: UsageHit) -> bool {
    st.hover == Some(h) || st.pressed == Some(h)
}

/// Draws the view laid out in `l` for the summary `s` of `d` (see `view_summary`). With
/// `st.empty` every value is "—" and no bar is drawn, whatever `s` holds. The MODELS tooltip
/// is drawn last.
pub fn draw_usage(
    c: &mut dyn Canvas,
    lay: &UsageLayout,
    sum: &UsageSummary,
    data: &UsageData,
    st: &UsageViewState,
) {
    draw_all(c, lay, sum, data, st);
}

/// [`draw_usage`], returning how many calls were dropped as misplaced (see [`Clip`]); the tests
/// require 0.
pub(super) fn draw_all(
    c: &mut dyn Canvas,
    lay: &UsageLayout,
    sum: &UsageSummary,
    data: &UsageData,
    st: &UsageViewState,
) -> usize {
    let c = &mut Clip {
        c,
        pane: lay.pane,
        misplaced: 0,
    };
    draw_header(c, lay, st);
    if st.empty {
        draw_empty_note(c, lay, &st.source);
    }
    draw_kpis(c, lay, sum, st.empty);
    draw_limits(c, lay, data);
    draw_tokens(c, lay.tokens, sum, st.empty);
    draw_heat(c, lay.heat, sum, st.empty);
    draw_models(c, lay, sum, data, st);
    draw_agents(c, lay, sum, data, st);
    if !st.empty {
        draw_tooltip(c, lay, sum, data, st);
    }
    c.misplaced
}

/// Title, range, segmented control and the esc chip.
fn draw_header(c: &mut Clip<'_>, lay: &UsageLayout, st: &UsageViewState) {
    c.text(
        lay.title,
        "Agent usage",
        TextStyle::Title,
        TEXT,
        Align::Start,
    );
    let subtitle = match &st.source {
        UsageSource::Reading => format!("{} \u{b7} reading\u{2026}", range_label(st.range)),
        UsageSource::Read(at) => format!("{} \u{b7} updated {at}", range_label(st.range)),
        UsageSource::Off | UsageSource::Failed => range_label(st.range).to_owned(),
    };
    c.text(
        lay.subtitle,
        &subtitle,
        TextStyle::Body,
        TEXT_SECONDARY,
        Align::Start,
    );
    if visible(lay.pane, lay.segmented) {
        c.fill_round_rect(lay.segmented, 8.0, SURFACE_1);
        c.stroke_round_rect(lay.segmented, 8.0, 1.0, SEARCH_BORDER);
        for &(range, r) in &lay.segments {
            let active = range == st.range;
            if active {
                c.fill_round_rect(r, 6.0, SURFACE_3);
            } else if lit(st, UsageHit::Range(range)) {
                c.fill_round_rect(r, 6.0, SURFACE_2);
            }
            let color = if active { TEXT } else { TEXT_SECONDARY };
            c.text(
                r,
                segment_label(range),
                TextStyle::Body,
                color,
                Align::Center,
            );
        }
    }
    if visible(lay.pane, lay.esc) {
        if lit(st, UsageHit::Esc) {
            c.fill_round_rect(lay.esc, 4.0, SURFACE_2);
        }
        c.stroke_round_rect(lay.esc, 4.0, 1.0, CHIP_BORDER);
        c.text(
            lay.esc,
            "esc",
            TextStyle::Tiny,
            TEXT_SECONDARY,
            Align::Center,
        );
    }
}

fn draw_empty_note(c: &mut Clip<'_>, lay: &UsageLayout, source: &UsageSource) {
    let r = lay.empty_note;
    if !visible(lay.pane, r) {
        return;
    }
    let (title, note) = match source {
        UsageSource::Reading => (
            "Reading the agents\u{2019} logs\u{2026}",
            "Claude Code and Codex CLI, on this computer only",
        ),
        UsageSource::Read(_) => (
            "No agent data yet",
            "Usage appears here once Claude Code or Codex CLI has worked",
        ),
        UsageSource::Off => (
            "Agent usage is off",
            "Set agent_usage = true in config.toml to turn it on",
        ),
        UsageSource::Failed => (
            "The agents\u{2019} logs could not be read",
            "Press F5 to try again",
        ),
    };
    c.text(
        rect(r.x, r.y, r.w, 22.0),
        title,
        TextStyle::BodyMed,
        TEXT,
        Align::Center,
    );
    c.text(
        rect(r.x, r.y + 24.0, r.w, 18.0),
        note,
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::Center,
    );
}

/// "LABEL ──── summary": the label on the left, a hairline, the summary on the right.
fn draw_head(c: &mut Clip<'_>, pane: RectF, r: RectF, label: &str, summary: &str) {
    if !visible(pane, r) {
        return;
    }
    let lw = c.measure(label, TextStyle::Label).min(r.w);
    c.text(
        rect(r.x, r.y, lw, r.h),
        label,
        TextStyle::Label,
        TEXT_SECONDARY,
        Align::Start,
    );
    let sw = c
        .measure(summary, TextStyle::Small)
        .min((r.w - lw - 24.0).max(0.0));
    if sw > 0.0 {
        c.text(
            rect(r.x + r.w - sw, r.y, sw, r.h),
            summary,
            TextStyle::Small,
            TEXT_SECONDARY,
            Align::End,
        );
    }
    let from = r.x + lw + 12.0;
    let to = r.x + r.w - if sw > 0.0 { sw + 12.0 } else { 0.0 };
    if to > from {
        let y = r.y + r.h / 2.0;
        c.line((from, y), (to, y), 1.0, SEARCH_BORDER);
    }
}

/// What a KPI card says.
struct Card {
    label: &'static str,
    value: String,
    sub: String,
    delta: Option<i32>,
    /// Whether more is good news, which makes the variation green.
    more_is_good: bool,
}

fn kpi_cards(sum: &UsageSummary) -> [Card; KPIS] {
    let x10 = sum.output_per_turn_x10;
    let per_turn = if x10 < 10_000 {
        format!("{}.{} per turn", x10 / 10, x10 % 10)
    } else {
        format!(
            "{} per turn",
            format_tokens(x10 / 10 + u64::from(x10 % 10 >= 5))
        )
    };
    let card = |label, value, sub, delta| Card {
        label,
        value,
        sub,
        delta,
        more_is_good: true,
    };
    let cost = Cost {
        nano: sum.cost.value,
        unpriced: sum.unpriced,
    };
    let cost_note = match sum.unpriced {
        0 => "at API list prices".to_owned(),
        1 => "1 turn has no price".to_owned(),
        n => format!("{} turns have no price", format_count(n)),
    };
    [
        card(
            "INPUT TOKENS",
            format_tokens(sum.input.value),
            format!("{}% from cache", sum.cache_pct),
            sum.input.delta_pct,
        ),
        card(
            "OUTPUT TOKENS",
            format_tokens(sum.output.value),
            per_turn,
            sum.output.delta_pct,
        ),
        Card {
            more_is_good: false,
            ..card(
                "EST. COST",
                format_cost(cost),
                cost_note,
                sum.cost.delta_pct,
            )
        },
        card(
            "TASKS",
            format_count(sum.tasks.value),
            format!("{} turns", format_count(sum.turns)),
            sum.tasks.delta_pct,
        ),
        card(
            "AGENT TIME",
            format_duration(sum.agent_ms.value),
            format!("up to {} at once", sum.max_concurrent),
            sum.agent_ms.delta_pct,
        ),
    ]
}

fn draw_kpis(c: &mut Clip<'_>, lay: &UsageLayout, sum: &UsageSummary, empty: bool) {
    for ((mut card, &r), series) in kpi_cards(sum).into_iter().zip(&lay.kpis).zip(&sum.mini) {
        if !visible(lay.pane, r) {
            continue;
        }
        if empty {
            DASH.clone_into(&mut card.value);
            DASH.clone_into(&mut card.sub);
            card.delta = None;
        }
        let bars_top = draw_kpi_card(c, r, &card);
        if !empty {
            draw_mini_bars(c, r, bars_top, series);
        }
    }
}

/// PLAN LIMITS: how much of each window of a plan is spent, and when it starts again.
fn draw_limits(c: &mut Clip<'_>, lay: &UsageLayout, data: &UsageData) {
    if lay.limit_rows.is_empty() {
        return;
    }
    let pane = lay.pane;
    draw_head(
        c,
        pane,
        lay.limits.head,
        "PLAN LIMITS",
        "as the agent last said",
    );
    for &(i, row) in &lay.limit_rows {
        if !visible(pane, row) {
            continue;
        }
        let Some((limit, (name, logo))) = data
            .limits
            .get(i)
            .and_then(|l| Some((l, data.agents.get(l.agent)?)))
        else {
            continue;
        };
        let used = format!("{}% used", (limit.used_permille + 5) / 10);
        let resets = format!("resets {}", limit.resets);
        let right = row.x + row.w - 8.0;
        let used_w = 72.0;
        // The reset goes first when there is no room for everything.
        let resets_w = if row.w >= 480.0 { 164.0 } else { 0.0 };
        let used_x = right - resets_w - used_w;
        let name_x = row.x + 8.0;
        let room = (used_x - 12.0 - name_x).max(0.0);
        let name_w = room.min(210.0);
        draw_name(
            c,
            rect(name_x, row.y, name_w, row.h),
            Some(*logo),
            TEXT,
            16.0,
            &format!("{name} \u{b7} {}", limit.window),
            TEXT,
        );
        let bar = rect(name_x + name_w + 8.0, row.y, room - name_w - 8.0, row.h);
        if bar.w >= 40.0 {
            let color = if limit.used_permille >= 900 {
                LIMIT_HIGH
            } else {
                AGENT_BAR
            };
            draw_bar(c, bar, 1.0, SURFACE_3);
            draw_bar(c, bar, ratio(limit.used_permille.into(), 1000), color);
        }
        let texts = [
            (rect(used_x, row.y, used_w, row.h), &used, TEXT),
            (
                rect(right - resets_w, row.y, resets_w, row.h),
                &resets,
                TEXT_SECONDARY,
            ),
        ];
        for (r, s, color) in texts {
            c.text(r, s, TextStyle::Body, color, Align::End);
        }
    }
}

const PILL_H: f32 = 18.0;
/// Top of the pill, inside the card, when it takes a line of its own under the subtitle.
const PILL_OWN_LINE_Y: f32 = 78.0;

/// Where the variation pill of a card goes: right of the label, else of the value, else of
/// the subtitle, else on a line of its own under the subtitle (narrow cards). The label is
/// never cut to make room for the pill.
fn place_pill(c: &mut Clip<'_>, inner: RectF, texts: [(&str, TextStyle); 3], w: f32) -> RectF {
    let rows = [(0.0, 18.0), (20.0, 40.0), (60.0, 16.0)];
    for ((s, style), (dy, h)) in texts.into_iter().zip(rows) {
        if c.measure(s, style) + 8.0 + w <= inner.w {
            return rect(
                inner.x + inner.w - w,
                inner.y + dy + (h - PILL_H) / 2.0,
                w,
                PILL_H,
            );
        }
    }
    rect(inner.x, inner.y + PILL_OWN_LINE_Y, w, PILL_H)
}

/// A KPI card without its mini-bars; returns the top of the room left for them.
fn draw_kpi_card(c: &mut Clip<'_>, r: RectF, card: &Card) -> f32 {
    let (label, value, sub) = (card.label, card.value.as_str(), card.sub.as_str());
    c.fill_round_rect(r, CARD_RADIUS, CARD_BG);
    c.stroke_round_rect(r, CARD_RADIUS, 1.0, CARD_STROKE);
    let inner = rect(r.x + 16.0, r.y + 14.0, (r.w - 32.0).max(0.0), r.h - 28.0);
    let base = inner.y + inner.h;
    let mut bars_top = base - 31.0;
    // Variation pill: green when up, neutral grey when flat or down and for a cost.
    if let Some(p) = card.delta {
        let txt = format_delta(p);
        let w = c.measure(&txt, TextStyle::Small) + 12.0;
        if w <= inner.w {
            let texts = [
                (label, TextStyle::Label),
                (value, TextStyle::Kpi),
                (sub, TextStyle::Small),
            ];
            let pr = place_pill(c, inner, texts, w);
            if pr.y >= inner.y + PILL_OWN_LINE_Y {
                bars_top = pr.y + PILL_H + 4.0;
            }
            let (bg, fg) = if p > 0 && card.more_is_good {
                (DELTA_BG, DELTA_FG)
            } else {
                (SURFACE_2, TEXT_SECONDARY)
            };
            c.fill_round_rect(pr, 4.0, bg);
            c.text(pr, &txt, TextStyle::Small, fg, Align::Center);
        }
    }
    let rows = [
        (0.0, 18.0, label, TextStyle::Label, TEXT_SECONDARY),
        (20.0, 40.0, value, TextStyle::Kpi, TEXT),
        (60.0, 16.0, sub, TextStyle::Small, TEXT_SECONDARY),
    ];
    for (dy, h, s, style, color) in rows {
        // Only as wide as the text, so the pill beside it is never covered.
        let w = c.measure(s, style).min(inner.w);
        c.text(
            rect(inner.x, inner.y + dy, w, h),
            s,
            style,
            color,
            Align::Start,
        );
    }
    c.line(
        (inner.x, base - 0.5),
        (inner.x + inner.w, base - 0.5),
        1.0,
        SURFACE_3,
    );
    bars_top
}

/// The mini-bars of the card `r`, from `top` down to its baseline.
fn draw_mini_bars(c: &mut Clip<'_>, r: RectF, top: f32, series: &[u64]) {
    let max = series.iter().copied().max().unwrap_or(0);
    if series.is_empty() || max == 0 {
        return;
    }
    let base = r.y + r.h - 14.0;
    let area = rect(
        r.x + 22.0,
        top,
        (r.w - 44.0).max(0.0),
        (base - 1.0 - top).max(0.0),
    );
    let slot = area.w / count(series.len());
    let gap = (slot * 0.3).min(10.0);
    for (j, &v) in series.iter().enumerate() {
        let h = area.h * ratio(v, max);
        if h > 0.0 {
            c.fill_round_rect(
                rect(
                    area.x + count(j) * slot + gap / 2.0,
                    area.y + area.h - h,
                    slot - gap,
                    h,
                ),
                2.0,
                MINI_BAR,
            );
        }
    }
}

fn draw_tokens(c: &mut Clip<'_>, sec: Section, sum: &UsageSummary, empty: bool) {
    let pane = c.pane;
    let days = sum.by_day.len();
    let summary = if empty {
        DASH.to_owned()
    } else {
        format!(
            "{} of {} days with agents \u{b7} {}/day",
            sum.days_active,
            days,
            format_tokens(sum.per_day_avg)
        )
    };
    draw_head(c, pane, sec.head, "TOKENS BY DAY", &summary);
    let b = sec.body;
    if !visible(pane, b) {
        return;
    }
    let max_in = sum.by_day.iter().map(|d| d.0).max().unwrap_or(0);
    let max_out = sum.by_day.iter().map(|d| d.1).max().unwrap_or(0);
    let axis = |y: f32, h: f32| rect(b.x, b.y + y, TOKENS_AXIS_W.min(b.w), h);
    let (in_txt, out_txt) = if empty {
        (DASH.to_owned(), DASH.to_owned())
    } else {
        (format_tokens(max_in), format_tokens(max_out))
    };
    c.text(
        axis(4.0, 16.0),
        &in_txt,
        TextStyle::Small,
        TEXT,
        Align::Start,
    );
    c.text(
        axis(20.0, 16.0),
        "input",
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::Start,
    );
    let out_y = TOKENS_IN_H + 1.0 + 18.0;
    c.text(
        axis(out_y, 16.0),
        &out_txt,
        TextStyle::Small,
        TEXT,
        Align::Start,
    );
    c.text(
        axis(out_y + 16.0, 16.0),
        "output",
        TextStyle::Small,
        OUTPUT_BAR,
        Align::Start,
    );

    let cx = b.x + TOKENS_AXIS_W + TOKENS_AXIS_GAP;
    let cw = b.w - TOKENS_AXIS_W - TOKENS_AXIS_GAP;
    if cw <= 0.0 {
        return;
    }
    let base = b.y + TOKENS_IN_H;
    c.line((cx, base + 0.5), (cx + cw, base + 0.5), 1.0, CHIP_BORDER);
    let label_r = |x: f32, w: f32| rect(x, b.y + TOKENS_LABEL_Y, w.min(cw), 16.0);
    c.text(
        label_r(cx + (cw - 60.0).max(0.0), 60.0),
        "today",
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::End,
    );
    if empty || days == 0 {
        return;
    }
    if days > 1 && cw >= 200.0 {
        c.text(
            label_r(cx, 100.0),
            &format!("{} days ago", days - 1),
            TextStyle::Small,
            TEXT_SECONDARY,
            Align::Start,
        );
    }
    let slot = cw / count(days);
    let bw = if slot >= 3.0 {
        (slot * 0.6).min(34.0)
    } else {
        slot
    };
    for (i, &(input, output)) in sum.by_day.iter().enumerate() {
        let x = cx + count(i) * slot + (slot - bw) / 2.0;
        let ih = TOKENS_IN_H * ratio(input, max_in);
        if ih > 0.0 {
            c.fill_rect(rect(x, base - ih, bw, ih), INPUT_BAR);
        }
        let oh = TOKENS_OUT_H * ratio(output, max_out);
        if oh > 0.0 {
            c.fill_rect(rect(x, base + 1.0, bw, oh), OUTPUT_BAR);
        }
    }
}

/// Shade of each heat cell: 0 for no activity, then 1..=5 by quintile of the active cells.
fn heat_levels(heat: &[[u64; 24]; 7]) -> [[usize; 24]; 7] {
    let mut active: Vec<u64> = heat.iter().flatten().copied().filter(|&v| v > 0).collect();
    active.sort_unstable();
    let n = active.len();
    let mut out = [[0; 24]; 7];
    for (w, row) in heat.iter().enumerate() {
        for (h, &v) in row.iter().enumerate() {
            if v > 0 {
                let below = active.partition_point(|&x| x < v);
                // The hottest cells always get the top shade, even when every active cell
                // has the same value.
                out[w][h] = if Some(&v) == active.last() {
                    5
                } else {
                    (1 + below * 5 / n.max(1)).min(5)
                };
            }
        }
    }
    out
}

fn draw_heat(c: &mut Clip<'_>, sec: Section, sum: &UsageSummary, empty: bool) {
    let pane = c.pane;
    let summary = match sum.busiest {
        Some((w, h)) if !empty => format!(
            "most active {} {h} h",
            DAYS.get(usize::from(w)).copied().unwrap_or(DASH)
        ),
        _ => format!("most active {DASH}"),
    };
    draw_head(c, pane, sec.head, "WHEN THEY WORK", &summary);
    let b = sec.body;
    let cx = b.x + HEAT_LABEL_W;
    let cell_w = ((b.w - HEAT_LABEL_W - 23.0 * HEAT_GAP) / 24.0).max(0.0);
    let levels = if empty {
        [[0; 24]; 7]
    } else {
        heat_levels(&sum.heat)
    };
    for (w, row) in levels.iter().enumerate() {
        let y = b.y + count(w) * (HEAT_CELL_H + HEAT_GAP);
        if !visible(pane, rect(b.x, y, b.w, HEAT_CELL_H)) {
            continue;
        }
        c.text(
            rect(b.x, y, 14.0_f32.min(b.w), HEAT_CELL_H),
            DAY_LETTERS[w],
            TextStyle::Tiny,
            TEXT_SECONDARY,
            Align::Start,
        );
        if cell_w <= 0.0 {
            continue;
        }
        for (h, &level) in row.iter().enumerate() {
            c.fill_round_rect(
                rect(cx + count(h) * (cell_w + HEAT_GAP), y, cell_w, HEAT_CELL_H),
                2.0,
                HEAT[level],
            );
        }
    }

    // Hour axis.
    let axis = rect(b.x, b.y + HEAT_AXIS_Y, b.w, 14.0);
    if visible(pane, axis) && cell_w > 0.0 {
        for (k, label) in ["0", "6", "12", "18"].iter().enumerate() {
            let x = cx + count(k * 6) * (cell_w + HEAT_GAP);
            c.text(
                rect(x, axis.y, 6.0 * (cell_w + HEAT_GAP) - HEAT_GAP, axis.h),
                label,
                TextStyle::Tiny,
                TEXT_SECONDARY,
                Align::Start,
            );
        }
    }

    // Legend, right-aligned: less ■■■■■■ more.
    let legend = rect(b.x, b.y + HEAT_LEGEND_Y, b.w, 14.0);
    let less_w = c.measure("less", TextStyle::Tiny);
    let more_w = c.measure("more", TextStyle::Tiny);
    let squares_w = 6.0 * LEGEND_SQUARE + 5.0 * HEAT_GAP;
    let total = less_w + 6.0 + squares_w + 6.0 + more_w;
    if visible(pane, legend) && total <= b.w {
        let mut x = b.x + b.w - total;
        c.text(
            rect(x, legend.y, less_w, legend.h),
            "less",
            TextStyle::Tiny,
            TEXT_SECONDARY,
            Align::Start,
        );
        x += less_w + 6.0;
        for shade in HEAT {
            c.fill_round_rect(
                rect(x, legend.y + 2.0, LEGEND_SQUARE, LEGEND_SQUARE),
                2.0,
                shade,
            );
            x += LEGEND_SQUARE + HEAT_GAP;
        }
        x += 6.0 - HEAT_GAP;
        c.text(
            rect(x, legend.y, more_w, legend.h),
            "more",
            TextStyle::Tiny,
            TEXT_SECONDARY,
            Align::Start,
        );
    }
}

/// Columns of a MODELS or AGENTS row: name area (logo and name), bar, then the values: input,
/// output, cost, and tasks or time.
struct Cols {
    name: RectF,
    bar: RectF,
    values: [RectF; 4],
}

/// A row whose name would get less than this gives up its output column.
const NAME_MIN_W: f32 = 120.0;

/// The columns of `row`; `name_max` is the widest the name area gets and `last` the width of
/// the last value column. The bar goes when there is no room for it.
fn columns(row: RectF, name_max: f32, last: f32) -> Cols {
    let right = row.x + row.w - 8.0;
    let name_x = row.x + 8.0;
    let mut widths = [64.0, 64.0, 64.0, last];
    if right - name_x - widths.iter().map(|w| w + 8.0).sum::<f32>() < NAME_MIN_W {
        widths[1] = 0.0;
    }
    let mut values = [rect(0.0, row.y, 0.0, row.h); 4];
    let mut x = right;
    for (value, w) in values.iter_mut().zip(widths).rev() {
        if w > 0.0 {
            x -= w;
            *value = rect(x, row.y, w, row.h);
            x -= 8.0;
        }
    }
    let room = (x - name_x).max(0.0);
    let (name_w, bar_w) = if room >= name_max + 8.0 + 40.0 {
        (name_max, room - name_max - 8.0)
    } else {
        (room, 0.0)
    };
    // Values that do not fit in the row are dropped.
    for v in &mut values {
        if v.x < name_x {
            v.w = 0.0;
        }
    }
    Cols {
        name: rect(name_x, row.y, name_w, row.h),
        bar: rect(name_x + name_w + 8.0, row.y, bar_w, row.h),
        values,
    }
}

fn draw_columns_head(c: &mut Clip<'_>, row: RectF, cols: &Cols, last: &str) {
    if !visible(c.pane, row) {
        return;
    }
    for (r, s) in cols
        .values
        .iter()
        .zip(["input", "output", "est. cost", last])
    {
        c.text(*r, s, TextStyle::Small, TEXT_SECONDARY, Align::End);
    }
}

/// A list row with nothing in it: "—" for the name and each value.
fn draw_skeleton_row(c: &mut Clip<'_>, row: RectF, cols: &Cols) {
    if !visible(c.pane, row) {
        return;
    }
    c.text(
        cols.name,
        DASH,
        TextStyle::Body,
        TEXT_SECONDARY,
        Align::Start,
    );
    for r in &cols.values {
        c.text(*r, DASH, TextStyle::Body, TEXT_SECONDARY, Align::End);
    }
}

/// The name area of a row: a logo (or a dot) of `logo_size`, then the name.
fn draw_name(
    c: &mut Clip<'_>,
    name: RectF,
    logo: Option<LogoId>,
    dot: Color,
    logo_size: f32,
    label: &str,
    color: Color,
) {
    let ly = name.y + (name.h - logo_size) / 2.0;
    if name.w >= logo_size {
        match logo {
            Some(id) => c.logo(id, rect(name.x, ly, logo_size, logo_size)),
            None => c.fill_round_rect(
                rect(
                    name.x + logo_size / 2.0 - 4.0,
                    name.y + name.h / 2.0 - 4.0,
                    8.0,
                    8.0,
                ),
                4.0,
                dot,
            ),
        }
    }
    let tx = name.x + logo_size + 10.0;
    c.text(
        rect(tx, name.y, (name.x + name.w - tx).max(0.0), name.h),
        label,
        TextStyle::Body,
        color,
        Align::Start,
    );
}

/// A bar of `fraction` of `area`, 6 DIP tall and centred.
fn draw_bar(c: &mut Clip<'_>, area: RectF, fraction: f32, color: Color) {
    let w = area.w * fraction;
    if w >= 1.0 {
        c.fill_round_rect(
            rect(area.x, area.y + area.h / 2.0 - 3.0, w, 6.0),
            3.0,
            color,
        );
    }
}

/// The bar of the token share by provider and its legend, at the top of the MODELS body `b`.
fn draw_providers(c: &mut Clip<'_>, pane: RectF, b: RectF, sum: &UsageSummary, empty: bool) {
    // Share of the tokens by provider; the last part reaches the end, so the bar is always
    // full even though the per-mille shares are rounded down.
    let bar_row = rect(b.x, b.y, b.w, PROVIDER_BAR_H);
    let parts: Vec<(Provider, u32)> = sum
        .providers
        .iter()
        .copied()
        .filter(|&(_, share)| share > 0)
        .collect();
    if visible(pane, bar_row) {
        if empty || parts.is_empty() {
            c.fill_round_rect(bar_row, 2.0, SURFACE_2);
        } else {
            let avail = (b.w - 3.0 * count(parts.len() - 1)).max(0.0);
            let mut x = b.x;
            for (i, &(p, share)) in parts.iter().enumerate() {
                let w = if i + 1 == parts.len() {
                    b.x + b.w - x
                } else {
                    avail * f32::from(u16::try_from(share.min(1000)).unwrap_or(1000)) / 1000.0
                };
                if w > 0.0 {
                    c.fill_round_rect(rect(x, b.y, w, PROVIDER_BAR_H), 2.0, provider_color(p));
                }
                x += w + 3.0;
            }
        }
    }

    // Legend: a dot and "Provider N%" for each part.
    let legend = rect(b.x, b.y + PROVIDER_LEGEND_Y, b.w, 16.0);
    if !empty && visible(pane, legend) {
        let mut x = legend.x;
        for &(p, share) in &parts {
            let txt = format!("{} {}%", provider_name(p), (share + 5) / 10);
            let tw = c.measure(&txt, TextStyle::Small);
            if x + 14.0 + tw > legend.x + legend.w {
                break;
            }
            c.fill_round_rect(rect(x, legend.y + 4.0, 8.0, 8.0), 4.0, provider_color(p));
            c.text(
                rect(x + 14.0, legend.y, tw, legend.h),
                &txt,
                TextStyle::Small,
                TEXT_SECONDARY,
                Align::Start,
            );
            x += 14.0 + tw + 18.0;
        }
    }
}

fn draw_models(
    c: &mut Clip<'_>,
    lay: &UsageLayout,
    sum: &UsageSummary,
    data: &UsageData,
    st: &UsageViewState,
) {
    let pane = lay.pane;
    let empty = st.empty;
    let summary = if empty {
        DASH.to_owned()
    } else {
        plural(sum.models.len(), "model", "models")
    };
    draw_head(c, pane, lay.models.head, "MODELS", &summary);
    let b = lay.models.body;

    draw_providers(c, pane, b, sum, empty);

    let head_row = rect(b.x, b.y + MODEL_COLUMNS_Y, b.w, 16.0);
    draw_columns_head(c, head_row, &columns(head_row, 200.0, 44.0), "tasks");

    if lay.model_rows.is_empty() {
        let row = rect(
            b.x,
            lay.models.body.y + MODEL_COLUMNS_Y + 22.0,
            b.w,
            MODEL_ROW_H,
        );
        draw_skeleton_row(c, row, &columns(row, 200.0, 44.0));
        return;
    }
    let max_input = sum.models.iter().map(|m| m.input).max().unwrap_or(0);
    for (&(m, row), line) in lay.model_rows.iter().zip(&sum.models) {
        if !visible(pane, row) {
            continue;
        }
        let Some((name, provider)) = data.models.get(m) else {
            continue;
        };
        if lit(st, UsageHit::Model(m)) {
            c.fill_round_rect(row, ROW_RADIUS, ROW_HOVER);
        }
        let cols = columns(row, 200.0, 44.0);
        draw_name(
            c,
            cols.name,
            provider_logo(*provider),
            provider_color(*provider),
            16.0,
            name,
            TEXT,
        );
        draw_bar(
            c,
            cols.bar,
            ratio(line.input, max_input),
            provider_color(*provider),
        );
        let vals = [
            (format_tokens(line.input), TEXT),
            (format_tokens(line.output), TEXT),
            (format_cost(line.cost), TEXT),
            (format_count(line.tasks), TEXT_SECONDARY),
        ];
        for (r, (v, color)) in cols.values.iter().zip(vals) {
            c.text(*r, &v, TextStyle::Body, color, Align::End);
        }
    }
    if visible(pane, lay.more) {
        let more = sum.models.len().saturating_sub(lay.model_rows.len());
        let name = columns(lay.more, 200.0, 44.0).name;
        c.text(
            rect(name.x + 26.0, name.y, (lay.more.w - 34.0).max(0.0), name.h),
            &format!(
                "{} more",
                format_count(u64::try_from(more).unwrap_or(u64::MAX))
            ),
            TextStyle::Small,
            TEXT_SECONDARY,
            Align::Start,
        );
    }
}

fn draw_agents(
    c: &mut Clip<'_>,
    lay: &UsageLayout,
    sum: &UsageSummary,
    data: &UsageData,
    st: &UsageViewState,
) {
    let pane = lay.pane;
    let summary = if st.empty {
        DASH.to_owned()
    } else {
        plural(sum.agents.len(), "agent", "agents")
    };
    draw_head(c, pane, lay.agents.head, "AGENTS", &summary);
    let b = lay.agents.body;
    let head_row = rect(b.x, b.y, b.w, HEAD_H);
    draw_columns_head(c, head_row, &columns(head_row, 170.0, 52.0), "time");

    if lay.agent_rows.is_empty() {
        let row = rect(b.x, b.y + HEAD_H + 4.0, b.w, AGENT_ROW_H);
        draw_skeleton_row(c, row, &columns(row, 170.0, 52.0));
    }
    let max_input = sum.agents.iter().map(|a| a.input).max().unwrap_or(0);
    for (&(a, row), line) in lay.agent_rows.iter().zip(&sum.agents) {
        if !visible(pane, row) {
            continue;
        }
        let Some((name, logo)) = data.agents.get(a) else {
            continue;
        };
        let selected = st.agent == Some(a);
        let dimmed = st.agent.is_some() && !selected;
        if selected || lit(st, UsageHit::Agent(a)) {
            c.fill_round_rect(row, ROW_RADIUS, ROW_HOVER);
        }
        let cols = columns(row, 170.0, 52.0);
        let (fg, bar) = if dimmed {
            (TEXT_SECONDARY, MINI_BAR)
        } else {
            (TEXT, AGENT_BAR)
        };
        draw_name(c, cols.name, Some(*logo), fg, 18.0, name, fg);
        draw_bar(c, cols.bar, ratio(line.input, max_input), bar);
        let vals = [
            (format_tokens(line.input), fg),
            (format_tokens(line.output), fg),
            (format_cost(line.cost), fg),
            (format_duration(line.ms), TEXT_SECONDARY),
        ];
        for (r, (v, color)) in cols.values.iter().zip(vals) {
            c.text(*r, &v, TextStyle::Body, color, Align::End);
        }
    }
    let note = lay.agent_note;
    if !st.empty && visible(pane, note) {
        c.text(
            rect(note.x + 8.0, note.y, (note.w - 8.0).max(0.0), note.h),
            "click one to see only its usage",
            TextStyle::Small,
            TEXT_SECONDARY,
            Align::Start,
        );
    }
}

/// The MODELS tooltip of the hovered row: name and provider, then input, output, cost and tasks.
/// Kept inside the pane: below the row, above it if there is no room, then clamped.
fn draw_tooltip(
    c: &mut Clip<'_>,
    lay: &UsageLayout,
    sum: &UsageSummary,
    data: &UsageData,
    st: &UsageViewState,
) {
    let Some(UsageHit::Model(model)) = st.hover else {
        return;
    };
    let pane = lay.pane;
    let Some(&(_, row)) = lay
        .model_rows
        .iter()
        .find(|(i, r)| *i == model && visible(pane, *r))
    else {
        return;
    };
    let (Some((name, provider)), Some(line)) = (
        data.models.get(model),
        sum.models.iter().find(|x| x.id == model),
    ) else {
        return;
    };
    let line1 = format!("{name} \u{b7} {}", provider_name(*provider));
    let line2 = format!(
        "input {} \u{b7} output {} \u{b7} {} \u{b7} {} tasks",
        format_tokens(line.input),
        format_tokens(line.output),
        format_cost(line.cost),
        format_count(line.tasks)
    );
    let text_w = c
        .measure(&line1, TextStyle::BodySemi)
        .max(c.measure(&line2, TextStyle::Small));
    let tip_w = (text_w + 24.0).min(360.0).min(pane.w - 8.0);
    let tip_h = 60.0;
    if tip_w <= 24.0 || tip_h > pane.h - 8.0 {
        return;
    }
    let below = row.y + row.h + 4.0;
    let y = if below + tip_h <= pane.y + pane.h - 4.0 {
        below
    } else {
        row.y - 4.0 - tip_h
    };
    let y = y.clamp(pane.y + 4.0, pane.y + pane.h - 4.0 - tip_h);
    let x = (row.x + 34.0).clamp(pane.x + 4.0, pane.x + pane.w - 4.0 - tip_w);
    let tip = rect(x, y, tip_w, tip_h);
    c.fill_round_rect(tip, TOOLTIP_RADIUS, TOOLTIP_BG);
    c.stroke_round_rect(tip, TOOLTIP_RADIUS, 1.0, TOOLTIP_STROKE);
    c.text(
        rect(x + 12.0, y + 12.0, tip_w - 24.0, 18.0),
        &line1,
        TextStyle::BodySemi,
        TEXT,
        Align::Start,
    );
    c.text(
        rect(x + 12.0, y + 32.0, tip_w - 24.0, 16.0),
        &line2,
        TextStyle::Small,
        TEXT_SECONDARY,
        Align::Start,
    );
}
