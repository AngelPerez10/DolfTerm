//! The companies behind the models: colours and their share.

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use super::clip::Clip;
use super::{count, rect};
use crate::chrome::theme::{
    AGENT_BAR, PROVIDER_ANTHROPIC, PROVIDER_GOOGLE, PROVIDER_OPENAI, PROVIDER_OTHER, SURFACE_2,
    TEXT_SECONDARY,
};
use crate::views::usage::layout::{PROVIDER_BAR_H, providers_legend, visible};
use crate::views::usage::model::{Provider, UsageSummary};
use crate::views::usage::texts::provider_share;

pub(super) fn provider_color(p: Provider) -> Color {
    match p {
        Provider::Anthropic => PROVIDER_ANTHROPIC,
        Provider::OpenAi => PROVIDER_OPENAI,
        Provider::Google => PROVIDER_GOOGLE,
        Provider::Other => PROVIDER_OTHER,
    }
}

/// Keep an agent's color consistent in its quota, usage row and model breakdown.
pub(super) fn agent_color(logo: LogoId) -> Color {
    match logo {
        LogoId::Claude => PROVIDER_ANTHROPIC,
        LogoId::OpenAi => PROVIDER_OPENAI,
        LogoId::Gemini | LogoId::Antigravity => PROVIDER_GOOGLE,
        _ => AGENT_BAR,
    }
}

pub(super) fn provider_logo(p: Provider) -> Option<LogoId> {
    match p {
        Provider::Anthropic => Some(LogoId::Claude),
        Provider::OpenAi => Some(LogoId::OpenAi),
        Provider::Google => Some(LogoId::Gemini),
        Provider::Other => None,
    }
}

/// The bar of the token share by provider and its legend, at the top of the MODELS body `b`.
pub(super) fn draw_providers(c: &mut Clip<'_>, b: RectF, sum: &UsageSummary, empty: bool) {
    // Share of the tokens by provider; the last part reaches the end, so the bar is always
    // full even though the per-mille shares are rounded down.
    let bar_row = rect(b.x, b.y, b.w, PROVIDER_BAR_H);
    let parts: Vec<(Provider, u32)> = sum
        .providers
        .iter()
        .copied()
        .filter(|&(_, share)| share > 0)
        .collect();
    if visible(c.pane, bar_row) {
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

    if empty || parts.is_empty() {
        return;
    }
    let legend = providers_legend(b);
    let wrap = legend.h > 16.0 && parts.len() > 2;
    let mut x = legend.x;
    for (index, &(provider, share)) in parts.iter().enumerate() {
        let label = provider_share(provider, share);
        let w = c.measure(&label, TextStyle::Small);
        let (left, top, room) = if wrap {
            let half = legend.w * 0.5;
            let left = if index % 2 == 0 {
                legend.x
            } else {
                legend.x + half
            };
            (left, legend.y + count(index / 2) * 16.0, half)
        } else {
            (
                x,
                legend.y + (legend.h - 16.0) * 0.5,
                legend.x + legend.w - x,
            )
        };
        let line = rect(left, top, (14.0 + w).min(room), 16.0);
        if line.w >= 14.0 && visible(c.pane, line) {
            c.fill_round_rect(
                rect(left, top + 4.0, 8.0, 8.0),
                4.0,
                provider_color(provider),
            );
            c.text(
                rect(left + 14.0, top, line.w - 14.0, line.h),
                &label,
                TextStyle::Small,
                TEXT_SECONDARY,
                Align::Start,
            );
        }
        x += 14.0 + w + 16.0;
    }
}
