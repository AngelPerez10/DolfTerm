//! The bar over a terminal: the folder of its focused pane, and the branch, the changes and the
//! language of the project the folder is in (spec §6.7).
//!
//! It is always as tall and only shows, so nothing under it moves when a shell enters or leaves a
//! repository. The folder and the branch are drawn, never logged (D24).

mod access;

use std::fmt;

use dolf_render::{Align, Canvas, Color, LogoId, RectF, TextStyle};

use crate::chrome::draw::hline;
use crate::chrome::theme::{
    ADDED_LINES, BG, CHANGED_FILES, HAIRLINE, REMOVED_LINES, SURFACE_2, TEXT, TEXT_SECONDARY,
};

const PAD: f32 = 14.0;
const GAP: f32 = 10.0;
const LOGO: f32 = 16.0;
const CHIP_H: f32 = 20.0;
const CHIP_PAD: f32 = 8.0;
const CHIP_RADIUS: f32 = 6.0;
/// Space between two of the numbers.
const NUMBER_GAP: f32 = 6.0;
/// Narrowest folder and branch that say something.
const MIN_FOLDER: f32 = 72.0;
const MIN_BRANCH: f32 = 48.0;
/// A longer branch is cut: the folder matters more.
const MAX_BRANCH: f32 = 260.0;
const BODY: TextStyle = TextStyle::Body;
const SMALL: TextStyle = TextStyle::Small;

/// What the bar says.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ProjectView {
    /// The folder, with `\\` between names.
    pub folder: String,
    pub language: Option<LogoId>,
    pub branch: Option<String>,
    pub changes: Option<ChangesView>,
}

/// Without the folder or the branch (D24).
impl fmt::Debug for ProjectView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProjectView")
            .field("language", &self.language)
            .field("branch", &self.branch.is_some())
            .field("changes", &self.changes)
            .finish_non_exhaustive()
    }
}

/// What changed since the last commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangesView {
    pub files: u32,
    /// Added and removed; `None` if there was too much to compare, and then there may be more
    /// files too.
    pub lines: Option<(u32, u32)>,
}

impl ChangesView {
    /// The numbers that are not zero, with their colours; nothing if nothing changed.
    fn parts(self) -> Vec<(String, Color)> {
        let (added, removed) = self.lines.unwrap_or_default();
        let more = if self.lines.is_none() { "…" } else { "" };
        // «±0…» would read as nothing.
        let count = match self.files {
            0 => String::new(),
            files => files.to_string(),
        };
        let files = (self.files > 0 || self.lines.is_none())
            .then(|| (format!("±{count}{more}"), CHANGED_FILES));
        let added = (added > 0).then(|| (format!("+{added}"), ADDED_LINES));
        let removed = (removed > 0).then(|| (format!("−{removed}"), REMOVED_LINES));
        [files, added, removed].into_iter().flatten().collect()
    }
}

/// The widths of what is in the bar: 0 for what does not fit.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Widths {
    folder: f32,
    branch: f32,
    numbers: f32,
}

impl Widths {
    /// Shares `free` between what takes `full` when there is room. The changes go first, and then
    /// the branch; before that the branch gets narrower, and then the folder.
    fn share(free: f32, full: Widths) -> Widths {
        let folder_min = full.folder.min(MIN_FOLDER);
        let branch_min = full.branch.min(MIN_BRANCH);
        let with_gap = |w: f32| if w > 0.0 { w + GAP } else { 0.0 };
        let branch_fits = folder_min + with_gap(branch_min) <= free;
        let branch_min = if branch_fits { branch_min } else { 0.0 };
        let least = folder_min + with_gap(branch_min) + with_gap(full.numbers);
        let numbers = if branch_fits && least <= free {
            full.numbers
        } else {
            0.0
        };
        let free = (free - with_gap(numbers)).max(0.0);
        let branch = if branch_min > 0.0 {
            let rest = free - full.folder - GAP;
            full.branch.min(rest.max(branch_min))
        } else {
            0.0
        };
        let folder = full.folder.min((free - with_gap(branch)).max(0.0));
        Widths {
            folder,
            branch,
            numbers,
        }
    }
}

/// Draws the bar in `r`.
pub fn draw_project_bar(c: &mut dyn Canvas, r: RectF, view: &ProjectView) {
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    c.fill_rect(r, BG);
    hline(c, r.x, r.x + r.w, r.y + r.h - 1.0, HAIRLINE);
    let row = RectF { h: r.h - 1.0, ..r };
    let mut x = r.x + PAD;
    if let Some(logo) = view.language {
        c.logo(logo, centred(row, x, LOGO, LOGO));
        x += LOGO + GAP;
    }
    let parts = view.changes.map_or_default(ChangesView::parts);
    let parts: Vec<_> = parts
        .into_iter()
        .map(|(text, color)| (c.measure(&text, SMALL), text, color))
        .collect();
    let branch = view.branch.as_deref().filter(|name| !name.is_empty());
    let full = Widths {
        folder: c.measure(&view.folder, BODY),
        branch: branch.map_or(0.0, |name| {
            (c.measure(name, SMALL) + 2.0 * CHIP_PAD).min(MAX_BRANCH)
        }),
        numbers: parts.iter().map(|(w, ..)| w + NUMBER_GAP).sum(),
    };
    let widths = Widths::share(r.x + r.w - PAD - x, full);
    let folder = fit_folder(c, &view.folder, widths.folder);
    let place = RectF {
        x,
        w: widths.folder,
        ..row
    };
    x += c.text(place, &folder, BODY, TEXT, Align::Start) + GAP;
    if let Some(name) = branch.filter(|_| widths.branch > 0.0) {
        let chip = centred(row, x, widths.branch, CHIP_H);
        c.fill_round_rect(chip, CHIP_RADIUS, SURFACE_2);
        let inside = RectF {
            x: chip.x + CHIP_PAD,
            w: chip.w - 2.0 * CHIP_PAD,
            ..chip
        };
        c.text(inside, name, SMALL, TEXT_SECONDARY, Align::Start);
        x += widths.branch + GAP;
    }
    if widths.numbers > 0.0 {
        for (w, text, color) in &parts {
            let place = RectF { x, w: *w, ..row };
            c.text(place, text, SMALL, *color, Align::Start);
            x += w + NUMBER_GAP;
        }
    }
}

/// A box of `w` x `h` at `x`, in the middle of `row`.
fn centred(row: RectF, x: f32, w: f32, h: f32) -> RectF {
    RectF {
        x,
        y: row.y + (row.h - h) / 2.0,
        w,
        h,
    }
}

/// `folder` without the first names that do not fit in `w`: the last ones say where the shell is.
/// One name that does not fit is left for the canvas to cut.
///
/// Any program may say a folder with thousands of names (S30), and this runs on every frame: only
/// a few of the ways to cut it are measured.
fn fit_folder(c: &mut dyn Canvas, folder: &str, w: f32) -> String {
    if c.measure(folder, BODY) <= w {
        return folder.to_owned();
    }
    let names: Vec<&str> = folder
        .match_indices('\\')
        .map(|(at, _)| &folder[at + 1..])
        .filter(|rest| !rest.is_empty())
        .collect();
    let cut = |rest: &str| format!("…\\{rest}");
    // The more names go, the narrower it is.
    let first = names.partition_point(|rest| c.measure(&cut(rest), BODY) > w);
    match names.get(first) {
        Some(rest) => cut(rest),
        None => names.last().copied().unwrap_or(folder).to_owned(),
    }
}

#[cfg(test)]
mod tests;
