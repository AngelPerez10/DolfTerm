//! The session list: its groups, what each row says and how old it is.

use std::time::Duration;

use dolf_render::RectF;

use super::list::is_active;
use super::{GROUP_GAP, HEADER_H, ROW_H, SessionRow};
use crate::chrome::ChromeState;

/// The groups of `rows`, as `(folder name, indices into rows)`.
///
/// Groups come in the order of their first tab and, inside a group, rows follow the tab order.
/// Upper and lower case are the same folder, as in Windows: `cd c:\\WORK` changes nothing.
#[must_use]
pub fn group_rows(rows: &[SessionRow]) -> Vec<(String, Vec<usize>)> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by_key(|&i| rows[i].tab);
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for i in order {
        match groups
            .iter_mut()
            .find(|(name, _)| same_folder(name, &rows[i].group))
        {
            Some((_, members)) => members.push(i),
            None => groups.push((rows[i].group.clone(), vec![i])),
        }
    }
    groups
}

fn same_folder(a: &str, b: &str) -> bool {
    folded(a).eq(folded(b))
}

/// What two names of the same folder have in common: Windows does not mind the case.
pub(in crate::chrome) fn folded(name: &str) -> impl Iterator<Item = char> {
    name.chars().flat_map(char::to_lowercase)
}

/// How long ago something happened: `now` under a minute, then whole minutes, hours and days.
#[must_use]
pub fn relative_age(d: Duration) -> String {
    let secs = d.as_secs();
    if secs < 60 {
        "now".to_owned()
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        format!("{}h", secs / 3600)
    } else {
        format!("{}d", secs / 86_400)
    }
}

/// One thing in the visible part of the list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::chrome) enum ListItem {
    /// The header of the group `group` (an index into the live groups).
    Header { group: usize, rect: RectF },
    /// The session `row` (an index into [`SidebarView::rows`]).
    Row { row: usize, rect: RectF },
}

/// The groups of the rows whose tab exists in `s`.
pub(in crate::chrome) fn live_groups(s: &ChromeState) -> Vec<(String, Vec<usize>)> {
    let mut groups = group_rows(&s.sidebar.rows);
    for (_, members) in &mut groups {
        members.retain(|&i| s.sidebar.rows[i].tab < s.tabs.len());
    }
    groups.retain(|(_, members)| !members.is_empty());
    groups
}

/// Places the part of the list that is visible, with its group headers (see the module docs for
/// the overflow rule).
pub(in crate::chrome) fn list_items(list: RectF, s: &ChromeState) -> Vec<ListItem> {
    let groups = live_groups(s);
    // The whole list in order: `(group, None)` is a header, `(group, Some(row))` a row.
    let flat: Vec<(usize, Option<usize>)> = groups
        .iter()
        .enumerate()
        .flat_map(|(g, (_, members))| {
            std::iter::once((g, None)).chain(members.iter().map(move |&r| (g, Some(r))))
        })
        .collect();
    let active_row = s.sidebar.rows.iter().position(|r| is_active(s, r));
    let bottom = list.y + list.h;
    let place = |start: usize| -> Vec<ListItem> {
        let mut items = Vec::new();
        let mut y = list.y;
        let mut cursor = start;
        // Starting inside a group: its header comes first.
        let mut pending_header = flat.get(start).and_then(|&(group, row)| row.map(|_| group));
        while pending_header.is_some() || cursor < flat.len() {
            let (group, row) = if let Some(group) = pending_header.take() {
                (group, None)
            } else {
                cursor += 1;
                flat[cursor - 1]
            };
            let (h, gap) = match row {
                None if y > list.y => (HEADER_H, GROUP_GAP),
                None => (HEADER_H, 0.0),
                Some(_) => (ROW_H, 0.0),
            };
            let rect = RectF {
                x: list.x,
                y: y + gap,
                w: list.w,
                h,
            };
            if rect.y + h > bottom {
                break;
            }
            y = rect.y + h;
            items.push(match row {
                None => ListItem::Header { group, rect },
                Some(row) => ListItem::Row { row, rect },
            });
        }
        items
    };
    let shows_active = |items: &[ListItem]| {
        active_row.is_none_or(|a| {
            items
                .iter()
                .any(|it| matches!(it, ListItem::Row { row, .. } if *row == a))
        })
    };
    (0..flat.len().max(1))
        .map(place)
        .find(|items| shows_active(items))
        .unwrap_or_else(|| place(0))
}

/// The title a row shows. An agent row (`agent_row`) drops the status symbols agents put in
/// front of their title (Claude Code's `✳`, braille spinners, bullets) and the spaces after
/// them: the row already shows the agent's state. Letters and digits are never dropped, and a
/// title made only of such symbols is shown whole.
#[must_use]
pub fn display_title(title: &str, agent_row: bool) -> &str {
    if !agent_row {
        return title;
    }
    let Some(first) = title.chars().next() else {
        return title;
    };
    if !is_status_symbol(first) {
        return title;
    }
    let rest = title.trim_start_matches(|ch: char| is_status_symbol(ch) || ch.is_whitespace());
    if rest.is_empty() { title } else { rest }
}

/// Whether `ch` is a symbol agents use to show their state in the title.
fn is_status_symbol(ch: char) -> bool {
    // The Dingbats block also holds the circled digits U+2776-U+2793, which are numeric: a
    // title such as "➊ step" keeps its digit.
    !ch.is_alphanumeric()
        && matches!(ch,
            '\u{2700}'..='\u{27BF}'
            | '\u{00B7}'
            | '\u{2022}'
            | '\u{25CF}'
            | '\u{25CB}'
            | '\u{25D0}'..='\u{25D3}'
            | '\u{2800}'..='\u{28FF}')
}
