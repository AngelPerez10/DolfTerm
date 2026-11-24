//! Budget checking for `cargo xtask bench`.

use std::collections::BTreeMap;

use anyhow::Context;
use serde::Deserialize;

/// Inclusive bounds of one metric.
#[derive(Debug, Deserialize)]
pub(crate) struct Bound {
    pub(crate) min: Option<f64>,
    pub(crate) max: Option<f64>,
}

/// A metric outside its bound, or missing from the report (`value: None`).
#[derive(Debug, PartialEq)]
pub(crate) struct Violation {
    pub(crate) metric: String,
    pub(crate) value: Option<f64>,
    pub(crate) bound: String,
}

/// Returns every budget the report does not satisfy, in metric-name order.
pub(crate) fn check(
    report: &BTreeMap<String, f64>,
    budgets: &BTreeMap<String, Bound>,
) -> Vec<Violation> {
    budgets
        .iter()
        .filter_map(|(metric, bound)| {
            let value = report.get(metric).copied();
            let ok = value.is_some_and(|v| {
                bound.min.is_none_or(|min| v >= min) && bound.max.is_none_or(|max| v <= max)
            });
            (!ok).then(|| Violation {
                metric: metric.clone(),
                value,
                bound: describe(bound),
            })
        })
        .collect()
}

/// Human-readable form of a bound, e.g. `>= 200` or `<= 15`.
pub(crate) fn describe(bound: &Bound) -> String {
    match (bound.min, bound.max) {
        (Some(min), Some(max)) => format!(">= {min} and <= {max}"),
        (Some(min), None) => format!(">= {min}"),
        (None, Some(max)) => format!("<= {max}"),
        (None, None) => "unbounded".to_string(),
    }
}

/// Converts a criterion `estimates.json` (mean in ns per 1 MiB iteration) to MB/s (10^6 bytes).
pub(crate) fn criterion_mb_s(estimates_json: &str) -> anyhow::Result<f64> {
    const MIB: f64 = 1_048_576.0;
    let value: serde_json::Value = serde_json::from_str(estimates_json)?;
    let ns = value["mean"]["point_estimate"]
        .as_f64()
        .filter(|ns| *ns > 0.0)
        .context("missing or non-positive mean.point_estimate")?;
    Ok(MIB / (ns / 1e9) / 1e6)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn within_bounds_has_no_violations() {
        let b = toml::from_str::<BTreeMap<String, Bound>>("a = { min = 10.0 }\nb = { max = 5.0 }")
            .unwrap();
        let r = BTreeMap::from([("a".to_string(), 12.0), ("b".to_string(), 5.0)]);
        assert_eq!(check(&r, &b), Vec::new());
    }

    #[test]
    fn out_of_bounds_and_missing_metrics_are_violations() {
        let b = toml::from_str::<BTreeMap<String, Bound>>(
            "a = { min = 10.0 }\nb = { max = 5.0 }\nc = { max = 1.0 }",
        )
        .unwrap();
        let r = BTreeMap::from([("a".to_string(), 9.9), ("b".to_string(), 5.1)]);
        let v = check(&r, &b);
        assert_eq!(
            v.iter().map(|x| x.metric.as_str()).collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        assert_eq!(v[2].value, None);
    }

    #[test]
    fn criterion_estimate_converts_to_mb_per_second() {
        // 1 MiB in 5_000_000 ns => 1_048_576 / 0.005 s = 209.7152 MB/s
        let json = r#"{"mean":{"point_estimate":5000000.0}}"#;
        assert!((criterion_mb_s(json).unwrap() - 209.7152).abs() < 1e-6);
    }
}
