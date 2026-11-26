//! Agent usage: the data model, the summaries the view shows, number formatting, and the
//! layout and drawing of the view.

mod draw;
mod format;
mod layout;
mod model;

// S24: never compiled into a release build, even with the feature on.
#[cfg(any(test, all(feature = "usage-fixture", debug_assertions)))]
mod fixture;
#[cfg(test)]
mod tests;

pub use draw::draw_usage;
// S24: never compiled into a release build, even with the feature on.
#[cfg(any(test, all(feature = "usage-fixture", debug_assertions)))]
pub use fixture::fixture;
pub use format::{format_count, format_delta, format_duration, format_tokens};
pub use layout::{Section, UsageHit, UsageLayout, UsageViewState, clamp_scroll, view_summary};
pub use model::{Kpi, Provider, Range, UsageData, UsageRecord, UsageSummary, summarize};
