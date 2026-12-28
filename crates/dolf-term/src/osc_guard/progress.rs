//! Progress reports (`OSC 9;4`).

/// Taskbar-style progress reported with `ESC ] 9 ; 4 ; state [; percent] ST`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// State 0: no progress.
    Clear,
    /// State 1, with its percentage (0-100).
    Normal(u8),
    /// State 2, with its percentage (0-100).
    Error(u8),
    /// State 3: busy without a known percentage.
    Indeterminate,
    /// State 4, with its percentage (0-100).
    Warning(u8),
}

impl Progress {
    /// The OSC 9;4 state number (0-4).
    #[must_use]
    pub fn state(self) -> u8 {
        match self {
            Progress::Clear => 0,
            Progress::Normal(_) => 1,
            Progress::Error(_) => 2,
            Progress::Indeterminate => 3,
            Progress::Warning(_) => 4,
        }
    }

    /// Whether the state reports work going on (states 1, 3 and 4).
    #[must_use]
    pub fn is_working(self) -> bool {
        matches!(
            self,
            Progress::Normal(_) | Progress::Indeterminate | Progress::Warning(_)
        )
    }
}

/// Several OSC 9;4 reports coalesced into one: the latest, and whether any of them reported
/// work. A run that starts and ends before the host looks (`9;4;3` then `9;4;0` in one read)
/// still shows that it worked, so the host can see it end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgressReport {
    /// The latest report.
    pub last: Progress,
    /// Some report since the previous take was a working state (1, 3 or 4).
    pub worked: bool,
}

impl ProgressReport {
    /// This report followed by the `later` one.
    #[must_use]
    pub fn then(self, later: ProgressReport) -> ProgressReport {
        ProgressReport {
            last: later.last,
            worked: self.worked || later.worked,
        }
    }

    /// Adds `later` to the coalesced report in `slot` (or fills it).
    pub fn merge_into(slot: &mut Option<ProgressReport>, later: ProgressReport) {
        *slot = Some(match *slot {
            Some(earlier) => earlier.then(later),
            None => later,
        });
    }
}

impl From<Progress> for ProgressReport {
    fn from(last: Progress) -> ProgressReport {
        ProgressReport {
            last,
            worked: last.is_working(),
        }
    }
}

/// Decimal number made only of ASCII digits; `None` if empty, not numeric or too large.
fn number(field: &[u8]) -> Option<u32> {
    if field.is_empty() {
        return None;
    }
    field.iter().try_fold(0u32, |n, &b| {
        if b.is_ascii_digit() {
            n.checked_mul(10)?.checked_add(u32::from(b - b'0'))
        } else {
            None
        }
    })
}

/// Parses what follows `9;4` in an OSC payload: `;state` or `;state;percent` (a missing or
/// empty percent is 0).
pub(super) fn parse_progress(rest: &[u8]) -> Option<Progress> {
    let fields = rest.strip_prefix(b";")?;
    let mut parts = fields.split(|&b| b == b';');
    let state = number(parts.next()?)?;
    let percent = match parts.next() {
        None | Some([]) => 0,
        Some(field) => number(field)?,
    };
    if parts.next().is_some() || percent > 100 {
        return None;
    }
    let percent = u8::try_from(percent).ok()?;
    Some(match state {
        0 => Progress::Clear,
        1 => Progress::Normal(percent),
        2 => Progress::Error(percent),
        3 => Progress::Indeterminate,
        4 => Progress::Warning(percent),
        _ => return None,
    })
}
