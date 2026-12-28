//! The companies behind the models: names, colours and their share.

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use super::clip::Clip;
use super::{count, rect};
use crate::chrome::theme::{
    PROVIDER_ANTHROPIC, PROVIDER_GOOGLE, PROVIDER_OPENAI, PROVIDER_OTHER, SURFACE_2, TEXT_SECONDARY,
};
use crate::views::usage::layout::{PROVIDER_BAR_H, PROVIDER_LEGEND_Y, visible};
use crate::views::usage::model::{Provider, UsageSummary};

pub(super) fn provider_name(p: Provider) -> &'static str {
    match p {
        Provider::Anthropic => "Anthropic",
        Provider::OpenAi => "OpenAI",
        Provider::Google => "Google",
        Provider::Other => "Other",
    }
}

pub(super) fn provider_color(p: Provider) -> Color {
    match p {
        Provider::Anthropic => PROVIDER_ANTHROPIC,
        Provider::OpenAi => PROVIDER_OPENAI,
        Provider::Google => PROVIDER_GOOGLE,
        Provider::Other => PROVIDER_OTHER,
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
pub(super) fn draw_providers(
    c: &mut Clip<'_>,
    pane: RectF,
    b: RectF,
    sum: &UsageSummary,
    empty: bool,
) {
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
