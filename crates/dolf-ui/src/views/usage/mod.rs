//! Agent usage: the data model, the summaries the view shows, number formatting, and the
//! layout and drawing of the view.

mod draw;
mod format;
mod layout;
mod model;

#[cfg(any(test, feature = "usage-fixture"))]
mod fixture;
#[cfg(test)]
mod tests;

pub use draw::draw_usage;
#[cfg(any(test, feature = "usage-fixture"))]
pub use fixture::fixture;
pub use format::{format_count, format_delta, format_duration, format_tokens};
pub use layout::{Section, UsageHit, UsageLayout, UsageViewState, clamp_scroll, view_summary};
pub use model::{Kpi, Provider, Range, UsageData, UsageRecord, UsageSummary, summarize};
