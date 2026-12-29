//! What of a header fits between its logo and its buttons.

/// Space after each thing.
pub(super) const GAP: f32 = 8.0;

/// How wide each thing is, in the order it is drawn; 0 for what is not there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Widths {
    pub(super) name: f32,
    pub(super) language: f32,
    pub(super) folder: f32,
    pub(super) branch: f32,
    pub(super) numbers: f32,
}

impl Widths {
    fn total(&self) -> f32 {
        let all = [
            self.name,
            self.language,
            self.folder,
            self.branch,
            self.numbers,
        ];
        let with_gaps: f32 = all.into_iter().filter(|&w| w > 0.0).map(|w| w + GAP).sum();
        (with_gaps - GAP).max(0.0)
    }
}

/// What of `full` is shown in `free`, and whether its folder is the whole of it: if all does not
/// fit, only the last name of the folder is, `last` wide. Then things go until the rest fits, what
/// matters least first.
pub(super) fn fit(free: f32, full: Widths, last: f32) -> (Widths, bool) {
    if full.total() <= free {
        return (full, true);
    }
    let mut shown = Widths {
        folder: last,
        ..full
    };
    let order: [fn(&mut Widths) -> &mut f32; 5] = [
        |w| &mut w.numbers,
        |w| &mut w.language,
        |w| &mut w.branch,
        |w| &mut w.folder,
        |w| &mut w.name,
    ];
    for thing in order {
        if shown.total() <= free {
            break;
        }
        *thing(&mut shown) = 0.0;
    }
    (shown, false)
}

/// The last name of `folder`, or all of it if it is a drive.
pub(super) fn last_name(folder: &str) -> &str {
    let names = folder.trim_end_matches('\\');
    match names.rsplit('\\').next() {
        Some(last) if !last.is_empty() && !last.ends_with(':') => last,
        _ => folder,
    }
}
