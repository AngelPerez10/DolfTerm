//! What assistive technology sees of Agent usage: the choices and every figure, as text.

#[cfg(test)]
mod tests;

use dolf_render::RectF;
use dolf_window::{AccessId, AccessRole};

use super::cards::kpi_cards;
use super::format::{format_cost, format_delta, format_duration, format_tokens};
use super::layout::{Section, UsageHit, UsageLayout, UsageViewState, providers_legend, visible};
use super::model::{UsageData, UsageSummary};
use super::texts;
use crate::access::{AccessTarget, AccessTree, Item};

/// The view to describe: what [`super::draw_usage`] draws.
#[derive(Debug, Clone, Copy)]
pub struct UsageAccess<'a> {
    pub layout: &'a UsageLayout,
    pub summary: &'a UsageSummary,
    pub data: &'a UsageData,
    pub state: &'a UsageViewState,
    /// The window has the focus, and the keys go to the view.
    pub focused: bool,
}

impl UsageAccess<'_> {
    /// The place of what is drawn in `r`: nowhere if the scroll leaves it out.
    fn seen(&self, r: RectF) -> RectF {
        if visible(self.layout.pane, r) {
            r
        } else {
            RectF::default()
        }
    }
}

fn key(i: usize) -> u64 {
    u64::try_from(i).unwrap_or(u64::MAX)
}

impl AccessTree {
    /// Adds the view.
    pub fn add_usage(&mut self, u: &UsageAccess<'_>) {
        let l = u.layout;
        let view = Item::new(AccessRole::Group, "usage-view", texts::TITLE, l.pane);
        let view = self.add(None, view.on(AccessTarget::View).focusable(u.focused));
        self.usage_text(
            u,
            view,
            "usage-period",
            &texts::subtitle(u.state),
            l.subtitle,
        );
        let range = Item::new(AccessRole::Group, "range", "Range", u.seen(l.segmented));
        let range = self.add(Some(view), range);
        for (i, &(period, rect)) in l.segments.iter().enumerate() {
            let choice = Item::new(
                AccessRole::Radio,
                "range-choice",
                texts::segment(period),
                u.seen(rect),
            );
            let choice = choice
                .key(key(i))
                .on(AccessTarget::Usage(UsageHit::Range(period)))
                .choice(period == u.state.range);
            self.add(Some(range), choice);
        }
        let close = Item::new(
            AccessRole::Button,
            "usage-close",
            "Close tab",
            u.seen(l.esc),
        );
        let close = close
            .help(Some("Esc"))
            .press(AccessTarget::Usage(UsageHit::Esc));
        self.add(Some(view), close);
        if u.state.empty {
            let (title, note) = texts::empty_note(&u.state.source);
            let said = format!("{title}. {note}");
            self.usage_text(u, view, "usage-note", &said, l.empty_note);
        }
        self.cards(u, view);
        self.limits(u, view);
        let summary = texts::tokens_summary(u.summary, u.state.empty);
        let tokens = self.section(view, "tokens", (texts::TOKENS, &summary), l.tokens);
        if !u.state.empty {
            let [input, output] = texts::peaks(u.summary, false);
            let peaks = format!("at most {input} input and {output} output in a day");
            self.usage_text(u, tokens, "peaks", &peaks, l.tokens.body);
        }
        let summary = texts::heat_summary(u.summary, u.state.empty);
        self.section(view, "hours", (texts::HEAT, &summary), l.heat);
        self.models(u, view);
        self.agents(u, view);
    }

    fn usage_text(
        &mut self,
        u: &UsageAccess<'_>,
        parent: AccessId,
        tag: &'static str,
        text: &str,
        rect: RectF,
    ) {
        let item = Item::new(AccessRole::Text, tag, text, u.seen(rect));
        self.add(Some(parent), item);
    }

    /// The headline figures.
    fn cards(&mut self, u: &UsageAccess<'_>, view: AccessId) {
        let cards = kpi_cards(u.summary, u.state.empty);
        for (i, (card, &rect)) in cards.iter().zip(&u.layout.kpis).enumerate() {
            let mut said = format!("{} {}", card.label, card.value);
            if !u.state.empty {
                said.push_str(", ");
                said.push_str(&card.sub);
            }
            if let Some(delta) = card.delta {
                said.push_str(", ");
                said.push_str(&format_delta(delta));
            }
            let item = Item::new(AccessRole::Text, "figure", &said, u.seen(rect));
            self.add(Some(view), item.key(key(i)));
        }
    }

    /// A block of the view, named after its title line. It is cut by the view, unlike its lines,
    /// which are drawn whole or not at all.
    fn section(
        &mut self,
        view: AccessId,
        tag: &'static str,
        (title, summary): (&str, &str),
        place: Section,
    ) -> AccessId {
        let bottom = (place.body.y + place.body.h).max(place.head.y + place.head.h);
        let rect = RectF {
            h: bottom - place.head.y,
            ..place.head
        };
        let name = format!("{title}, {summary}");
        let item = Item::new(AccessRole::Group, tag, &name, rect);
        self.add(Some(view), item)
    }

    fn limits(&mut self, u: &UsageAccess<'_>, view: AccessId) {
        if u.layout.limit_rows.is_empty() {
            return;
        }
        let limits = self.section(view, "limits", texts::LIMITS, u.layout.limits);
        for &(i, rect) in &u.layout.limit_rows {
            let Some(limit) = u.data.limits.get(i) else {
                continue;
            };
            let Some(name) = texts::limit_name(u.data, limit) else {
                continue;
            };
            let [used, resets] = texts::limit_state(limit);
            let said = format!("{name}, {used}, {resets}");
            let item = Item::new(AccessRole::Text, "limit", &said, u.seen(rect));
            self.add(Some(limits), item.key(key(i)));
        }
    }

    /// The models, each with what its tooltip says.
    fn models(&mut self, u: &UsageAccess<'_>, view: AccessId) {
        let summary = texts::models_summary(u.summary, u.state.empty);
        let place = u.layout.models;
        let models = self.section(view, "models", (texts::MODELS, &summary), place);
        if u.state.empty {
            return;
        }
        let shares = u.summary.providers.iter().filter(|(_, share)| *share > 0);
        let shares: Vec<String> = shares
            .map(|&(company, share)| texts::provider_share(company, share))
            .collect();
        if !shares.is_empty() {
            let legend = providers_legend(place.body);
            self.usage_text(u, models, "companies", &shares.join(", "), legend);
        }
        for (&(m, rect), line) in u.layout.model_rows.iter().zip(&u.summary.models) {
            let Some((name, company)) = u.data.models.get(m) else {
                continue;
            };
            let [name, figures] = texts::model_lines(name, *company, line);
            let said = format!("{name}, {figures}");
            let item = Item::new(AccessRole::Text, "model-usage", &said, u.seen(rect));
            self.add(Some(models), item.key(key(m)));
        }
        let more = u
            .summary
            .models
            .len()
            .saturating_sub(u.layout.model_rows.len());
        if more > 0 {
            self.usage_text(u, models, "more-models", &texts::more(more), u.layout.more);
        }
    }

    /// The agents: each is also a filter of the whole view.
    fn agents(&mut self, u: &UsageAccess<'_>, view: AccessId) {
        let summary = texts::agents_summary(u.summary, u.state.empty);
        let place = u.layout.agents;
        let agents = self.section(view, "agents", (texts::AGENTS, &summary), place);
        if u.state.empty || u.layout.agent_rows.is_empty() {
            return;
        }
        let rows = u.layout.agent_rows.iter().map(|(_, r)| *r);
        let around = rows.reduce(|a, b| RectF {
            h: b.y + b.h - a.y,
            ..a
        });
        let list = Item::new(
            AccessRole::List,
            "agent-list",
            texts::AGENTS,
            around.unwrap_or_default(),
        );
        let list = self.add(Some(agents), list.help(Some(texts::AGENTS_NOTE)));
        for (&(a, rect), line) in u.layout.agent_rows.iter().zip(&u.summary.agents) {
            let Some((name, _)) = u.data.agents.get(a) else {
                continue;
            };
            let said = format!(
                "{name}, input {}, output {}, {}, {}",
                format_tokens(line.input),
                format_tokens(line.output),
                format_cost(line.cost),
                format_duration(line.ms)
            );
            let item = Item::new(AccessRole::ListItem, "agent-usage", &said, u.seen(rect))
                .key(key(a))
                .press(AccessTarget::Usage(UsageHit::Agent(a)))
                .choice(u.state.agent == Some(a));
            self.add(Some(list), item);
        }
    }
}
