//! Agent usage: the data model, the summaries the view shows and number formatting.
//! Pure logic; drawing lives elsewhere.

mod format;
mod model;

#[cfg(any(test, feature = "usage-fixture"))]
mod fixture;

#[cfg(any(test, feature = "usage-fixture"))]
pub use fixture::fixture;
pub use format::{format_count, format_delta, format_duration, format_tokens};
pub use model::{Kpi, Provider, Range, UsageData, UsageRecord, UsageSummary, summarize};
