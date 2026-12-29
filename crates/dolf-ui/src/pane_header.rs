//! The header of a pane: what runs in it, the project of its folder, and the buttons that split,
//! maximize and close it (spec §6.7, E17).
//!
//! The pane with the focus is the one that stands out and always shows its buttons; the others
//! show them under the pointer. Their place is kept meanwhile, so nothing moves when they come.
//! Where there is no button the logo becomes a grip: from there the pane is dragged to another
//! place, if there is one.
//! The folder and the branch are drawn, never logged (D24).

mod access;
mod fit;
mod icons;
mod names;
mod project;

use std::fmt;

use dolf_render::{Align, Canvas, LogoId, RectF, TextStyle};

use crate::PaneId;
use crate::chrome::draw::{BRANCH_MARK, branch_label, hline};
use crate::chrome::theme::{
    DISABLED, HAIRLINE, ICON, PANE_BUTTON_HOVER, SESSION_META, SURFACE_1, TAB_ACTIVE, TEXT,
    TEXT_SECONDARY,
};
use fit::{GAP, Widths, fit, last_name};
pub use names::NoSplit;
pub use project::{ChangesView, ProjectView};

const LEFT_PAD: f32 = 12.0;
const RIGHT_PAD: f32 = 6.0;
const LOGO: f32 = 15.0;
const LANGUAGE: f32 = 14.0;
const BUTTON_W: f32 = 26.0;
const BUTTON_H: f32 = 24.0;
const BUTTON_GAP: f32 = 2.0;
const BUTTON_RADIUS: f32 = 5.0;
/// A longer name, branch or last folder is cut.
const MAX_TEXT: f32 = 160.0;
const NAME: TextStyle = TextStyle::BodySemi;
const SMALL: TextStyle = TextStyle::Small;

/// A button of a header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderButton {
    SplitRight,
    SplitDown,
    /// Maximizes the pane, or restores the maximized one.
    Maximize,
    Close,
}

/// What of a header is under a point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderPart {
    Button(HeaderButton),
    /// Where there is no button.
    Free,
}

/// Which buttons there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderMode {
    /// The only pane of its tab: its tab closes it, and it has the whole of it already.
    Single,
    /// One of several.
    Split,
    /// It has the whole tab, over the others.
    Maximized,
}

impl HeaderMode {
    /// Its buttons, left to right.
    fn buttons(self) -> &'static [HeaderButton] {
        use HeaderButton::{Close, Maximize, SplitDown, SplitRight};
        match self {
            HeaderMode::Single => &[SplitRight, SplitDown],
            HeaderMode::Split => &[SplitRight, SplitDown, Maximize, Close],
            HeaderMode::Maximized => &[Maximize, Close],
        }
    }
}

/// The header of a pane.
#[derive(Clone)]
pub struct PaneHeader {
    pub pane: PaneId,
    pub rect: RectF,
    /// The agent that runs in it, or its shell.
    pub logo: LogoId,
    pub name: String,
    pub project: ProjectView,
    /// It has the focus of its tab.
    pub focused: bool,
    pub mode: HeaderMode,
    /// Why it can not be split to the right, or down.
    pub right: Option<NoSplit>,
    pub down: Option<NoSplit>,
    /// What is under the pointer.
    pub hover: Option<HeaderPart>,
}

/// Without what it says (D24).
impl fmt::Debug for PaneHeader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PaneHeader")
            .field("pane", &self.pane)
            .field("focused", &self.focused)
            .field("mode", &self.mode)
            .field("hover", &self.hover)
            .finish_non_exhaustive()
    }
}

/// Where `button` goes in the header `rect`; `None` if it has no such button, or no room for it.
#[must_use]
pub fn header_button(rect: RectF, mode: HeaderMode, button: HeaderButton) -> Option<RectF> {
    let buttons = mode.buttons();
    let after = buttons.iter().rev().position(|&b| b == button)?;
    #[allow(clippy::cast_precision_loss)] // at most four
    let after = after as f32;
    let row = row_of(rect)?;
    let x = rect.x + rect.w - RIGHT_PAD - BUTTON_W - after * (BUTTON_W + BUTTON_GAP);
    (x >= rect.x).then(|| centred(row, x, BUTTON_W, BUTTON_H))
}

/// What of the header `rect` is under `p`.
#[must_use]
pub fn header_hit(rect: RectF, mode: HeaderMode, p: (f32, f32)) -> Option<HeaderPart> {
    if !rect.contains(p) {
        return None;
    }
    let on =
        |&button: &HeaderButton| header_button(rect, mode, button).is_some_and(|r| r.contains(p));
    let button = mode.buttons().iter().copied().find(on);
    Some(button.map_or(HeaderPart::Free, HeaderPart::Button))
}

/// Draws the header `h`.
pub fn draw_pane_header(c: &mut dyn Canvas, h: &PaneHeader) {
    let r = h.rect;
    if r.w <= 0.0 || r.h <= 0.0 {
        return;
    }
    c.fill_rect(r, if h.focused { TAB_ACTIVE } else { SURFACE_1 });
    let Some(row) = row_of(r) else {
        return;
    };
    hline(c, r.x, r.x + r.w, r.y + row.h, HAIRLINE);
    let mut places = h.mode.buttons().iter();
    let first = places.find_map(|&b| header_button(r, h.mode, b));
    let end = first.map_or(r.x + r.w - RIGHT_PAD, |first| first.x);
    draw_title(c, h, row, end - GAP);
    if h.focused || h.hover.is_some() {
        for &button in h.mode.buttons() {
            if let Some(place) = header_button(r, h.mode, button) {
                draw_button(c, h, button, place);
            }
        }
    }
}

/// The logo and the texts, from the left of `row` to `end`.
fn draw_title(c: &mut dyn Canvas, h: &PaneHeader, row: RectF, end: f32) {
    let mut x = row.x + LEFT_PAD;
    if x + LOGO > end {
        return;
    }
    let logo = centred(row, x, LOGO, LOGO);
    if h.mode == HeaderMode::Split && h.hover == Some(HeaderPart::Free) {
        icons::grip(c, logo, ICON);
    } else {
        c.logo(h.logo, logo);
    }
    x += LOGO + GAP;

    let project = &h.project;
    let numbers = project.changes.map_or_default(ChangesView::parts);
    let numbers: Vec<_> = numbers
        .into_iter()
        .map(|(text, color)| (c.measure(&text, SMALL), text, color))
        .collect();
    let branch = project.branch.as_deref().unwrap_or_default();
    let last = last_name(&project.folder);
    let mut width = |text: &str, style| match text {
        "" => 0.0,
        text => c.measure(text, style),
    };
    let full = Widths {
        name: width(&h.name, NAME).min(MAX_TEXT),
        language: project.language.map_or(0.0, |_| LANGUAGE),
        folder: width(&project.folder, SMALL),
        branch: match width(branch, SMALL) {
            w if w > 0.0 => (w + BRANCH_MARK).min(MAX_TEXT),
            _ => 0.0,
        },
        numbers: match numbers.iter().map(|(w, ..)| w + GAP).sum::<f32>() {
            w if w > 0.0 => w - GAP,
            _ => 0.0,
        },
    };
    let last_w = width(last, SMALL).min(MAX_TEXT);
    let (widths, whole) = fit(end - x, full, last_w);

    let mut place = |w: f32| {
        let r = RectF { x, w, ..row };
        x += if w > 0.0 { w + GAP } else { 0.0 };
        (w > 0.0).then_some(r)
    };
    if let Some(r) = place(widths.name) {
        let color = if h.focused { TEXT } else { SESSION_META };
        c.text(r, &h.name, NAME, color, Align::Start);
    }
    if let Some((r, logo)) = place(widths.language).zip(project.language) {
        c.logo(logo, centred(row, r.x, LANGUAGE, LANGUAGE));
    }
    if let Some(r) = place(widths.folder) {
        let folder = if whole { &project.folder } else { last };
        c.text(r, folder, SMALL, TEXT_SECONDARY, Align::Start);
    }
    if let Some(r) = place(widths.branch) {
        branch_label(c, r, branch);
    }
    if widths.numbers > 0.0 {
        for (w, text, color) in &numbers {
            if let Some(r) = place(*w) {
                c.text(r, text, SMALL, *color, Align::Start);
            }
        }
    }
}

fn draw_button(c: &mut dyn Canvas, h: &PaneHeader, button: HeaderButton, place: RectF) {
    let lit = h.hover == Some(HeaderPart::Button(button));
    let color = match (h.enabled(button), lit) {
        (false, _) => DISABLED,
        (true, true) => TEXT,
        (true, false) => ICON,
    };
    if lit && h.enabled(button) {
        c.fill_round_rect(place, BUTTON_RADIUS, PANE_BUTTON_HOVER);
    }
    icons::draw(c, button, h.mode == HeaderMode::Maximized, place, color);
}

/// The header without its line; `None` if it is cut so short that nothing fits in it.
fn row_of(rect: RectF) -> Option<RectF> {
    let h = rect.h - 1.0;
    (h >= BUTTON_H).then_some(RectF { h, ..rect })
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

#[cfg(test)]
mod tests;
