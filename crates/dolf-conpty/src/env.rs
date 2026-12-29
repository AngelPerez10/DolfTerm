//! Construction of the Unicode environment block passed to `CreateProcessW`.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;

use crate::PtyError;

const EQUALS: u16 = b'=' as u16;

/// Merges `overrides` into `base` and encodes the result as a `CREATE_UNICODE_ENVIRONMENT` block.
///
/// Names compare case-insensitively (as Windows does): an override replaces any base entry with
/// the same name, whatever its case, or takes it away if it is `None`. Entries are sorted
/// case-insensitively and encoded as `NAME=VALUE\0` … followed by a final `\0`. Hidden per-drive
/// entries such as `=C:` are kept.
///
/// # Errors
/// [`PtyError::InvalidEnv`] for an empty name, a `=` after the first character of a name, or a
/// NUL in a name or value.
pub fn build_environment_block(
    base: impl Iterator<Item = (OsString, OsString)>,
    overrides: &[(OsString, Option<OsString>)],
) -> Result<Vec<u16>, PtyError> {
    let mut merged: BTreeMap<Vec<u16>, (Vec<u16>, Vec<u16>)> = BTreeMap::new();
    for (name, value) in base {
        let (name, value) = validate(&name, &value)?;
        merged.insert(fold_case(&name), (name, value));
    }
    for (name, value) in overrides {
        let (name, wide) = validate(name, value.as_deref().unwrap_or_default())?;
        let key = fold_case(&name);
        if value.is_some() {
            merged.insert(key, (name, wide));
        } else {
            merged.remove(&key);
        }
    }
    let mut block = Vec::new();
    for (name, value) in merged.into_values() {
        block.extend_from_slice(&name);
        block.push(EQUALS);
        block.extend_from_slice(&value);
        block.push(0);
    }
    if block.is_empty() {
        // An empty block still needs its two terminating NULs.
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

fn validate(name: &OsStr, value: &OsStr) -> Result<(Vec<u16>, Vec<u16>), PtyError> {
    let name: Vec<u16> = name.encode_wide().collect();
    let value: Vec<u16> = value.encode_wide().collect();
    let bad_name = name.is_empty() || name.contains(&0) || name[1..].contains(&EQUALS);
    if bad_name || value.contains(&0) {
        return Err(PtyError::InvalidEnv);
    }
    Ok((name, value))
}

/// Upper-cases `name` with simple (one-to-one) mappings, the way Windows compares variable names.
fn fold_case(name: &[u16]) -> Vec<u16> {
    let mut out = Vec::with_capacity(name.len());
    for unit in char::decode_utf16(name.iter().copied()) {
        match unit {
            Ok(c) => {
                let upper = c.to_uppercase();
                let folded = if upper.len() == 1 {
                    upper.last().unwrap_or(c)
                } else {
                    c
                };
                out.extend_from_slice(folded.encode_utf16(&mut [0; 2]));
            }
            Err(e) => out.push(e.unpaired_surrogate()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::*;

    fn pairs(items: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
        items
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect()
    }

    /// Decodes a block back into its `KEY=VALUE` entries, checking the double-NUL terminator.
    fn entries(block: &[u16]) -> Vec<String> {
        assert!(block.len() >= 2, "block too short");
        assert_eq!(&block[block.len() - 2..], &[0, 0], "missing terminator");
        let body = &block[..block.len() - 1];
        body.split(|&c| c == 0)
            .filter(|s| !s.is_empty())
            .map(|s| String::from_utf16(s).unwrap())
            .collect()
    }

    fn build(base: &[(&str, &str)], overrides: &[(&str, &str)]) -> Result<Vec<String>, PtyError> {
        let overrides = pairs(overrides).into_iter().map(|(k, v)| (k, Some(v)));
        let overrides: Vec<_> = overrides.collect();
        build_environment_block(pairs(base).into_iter(), &overrides).map(|b| entries(&b))
    }

    #[test]
    fn a_variable_is_taken_away_whatever_its_case() {
        let base = pairs(&[("No_Color", "1"), ("NO_COLORS", "2"), ("A", "3")]);
        let without = |name: &str| {
            let overrides = [(OsString::from(name), None)];
            build_environment_block(base.clone().into_iter(), &overrides).map(|b| entries(&b))
        };
        assert_eq!(without("NO_COLOR").unwrap(), ["A=3", "NO_COLORS=2"]);
        assert_eq!(without("B").unwrap().len(), 3);
        assert!(matches!(without(""), Err(PtyError::InvalidEnv)));
        // The last one counts, as with two values.
        let name = || OsString::from("A");
        let twice = [(name(), None), (name(), Some("4".into()))];
        let block = build_environment_block(base.clone().into_iter(), &twice).unwrap();
        assert!(entries(&block).contains(&"A=4".to_owned()));
    }

    #[test]
    fn override_replaces_base_case_insensitively() {
        let out = build(&[("Path", r"C:\old"), ("X", "1")], &[("PATH", r"C:\new")]).unwrap();
        assert_eq!(out, vec![r"PATH=C:\new", "X=1"]);
    }

    #[test]
    fn entries_are_sorted_case_insensitively() {
        let out = build(
            &[("beta", "2"), ("Alpha", "1"), ("GAMMA", "3")],
            &[("delta", "4")],
        )
        .unwrap();
        assert_eq!(out, vec!["Alpha=1", "beta=2", "delta=4", "GAMMA=3"]);
    }

    #[test]
    fn drive_cwd_entries_are_kept() {
        let out = build(&[("=C:", r"C:\work"), ("A", "1")], &[]).unwrap();
        assert_eq!(out, vec![r"=C:=C:\work", "A=1"]);
    }

    #[test]
    fn values_may_contain_equals_and_be_empty() {
        let out = build(&[("A", "x=y"), ("B", "")], &[]).unwrap();
        assert_eq!(out, vec!["A=x=y", "B="]);
    }

    #[test]
    fn empty_environment_is_double_nul() {
        let block = build_environment_block(std::iter::empty(), &[]).unwrap();
        assert_eq!(block, vec![0, 0]);
    }

    #[test]
    fn invalid_names_and_nul_are_rejected() {
        assert!(matches!(
            build(&[], &[("A=B", "x")]),
            Err(PtyError::InvalidEnv)
        ));
        assert!(matches!(
            build(&[("A=B", "x")], &[]),
            Err(PtyError::InvalidEnv)
        ));
        assert!(matches!(
            build(&[], &[("", "x")]),
            Err(PtyError::InvalidEnv)
        ));
        assert!(matches!(
            build(&[], &[("A\0B", "x")]),
            Err(PtyError::InvalidEnv)
        ));
        assert!(matches!(
            build(&[], &[("A", "x\0y")]),
            Err(PtyError::InvalidEnv)
        ));
    }
}
