//! Agent usage: the data model, the summaries the view shows, number formatting, and the
//! layout, drawing and accessibility tree of the view.

mod access;
mod cards;
mod draw;
mod format;
mod layout;
mod model;
mod texts;

// S24: never compiled into a release build, even with the feature on.
#[cfg(any(test, all(feature = "usage-fixture", debug_assertions)))]
mod fixture;
#[cfg(test)]
mod tests;

pub use access::UsageAccess;
pub use draw::draw_usage;
// S24: never compiled into a release build, even with the feature on.
#[cfg(any(test, all(feature = "usage-fixture", debug_assertions)))]
pub use fixture::fixture;
pub use format::{
    WEEKDAYS, format_cost, format_count, format_delta, format_duration, format_tokens,
};
pub use layout::{
    Section, UsageHit, UsageLayout, UsageSource, UsageViewState, clamp_scroll, view_summary,
};
pub use model::{
    Cost, Kpi, Provider, Range, UsageData, UsageLimit, UsageLine, UsageRecord, UsageSummary,
    summarize,
};
