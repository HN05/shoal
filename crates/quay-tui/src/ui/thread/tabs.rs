use std::ops::Range;

use quay_core::views::{
    status::Tone,
    thread::{ThreadTab, ThreadView},
};
use ratatui::text::{Line, Span};

use crate::{
    shell::Tab,
    ui::{Palette, text, theme},
};

/// The most columns a thread's title takes in its tab.
const TITLE_COLUMNS: usize = 28;

/// The columns between two tabs.
const GAP: usize = 2;
/// The columns kept at each end for the count of tabs that do not fit.
const MORE_COLUMNS: usize = 4;

/// The tabs of `view` on one line of `columns`, with `shown` marked; none
/// for a space without threads, whose session is all there is to show.
/// Tabs that do not fit give way to a count at that end.
pub fn bar(
    view: &ThreadView,
    shown: Tab,
    palette: Palette,
    columns: usize,
) -> Option<Line<'static>> {
    if view.threads.is_empty() {
        return None;
    }
    let mut tabs = vec![label(Vec::new(), "session", palette, shown == Tab::Session)];
    tabs.extend(view.threads.iter().map(|tab| {
        let title = text::truncate(&tab.title, TITLE_COLUMNS);
        let name = format!("{} {title}", tab.number);
        label(mark(tab), &name, palette, shown == Tab::Thread(tab.thread))
    }));
    let at = (view.threads.iter())
        .position(|tab| shown == Tab::Thread(tab.thread))
        .map_or(0, |index| index + 1);
    let widths: Vec<usize> = tabs.iter().map(|tab| text::width(tab)).collect();
    let fits = fitting(&widths, at, columns);
    let mut spans = Vec::new();
    if fits.start > 0 {
        spans.push(Span::styled(format!("‹{} ", fits.start), theme::dim()));
    }
    let after = tabs.len() - fits.end;
    for (index, tab) in tabs.into_iter().enumerate() {
        if fits.contains(&index) {
            if index > fits.start {
                spans.push(Span::raw(" ".repeat(GAP)));
            }
            spans.extend(tab);
        }
    }
    if after > 0 {
        spans.push(Span::styled(format!(" {after}›"), theme::dim()));
    }
    Some(Line::from(spans))
}

/// The run of tabs around the one at `at` that fits `columns`, given each
/// tab's width: every tab where they all fit, or else as many as fit
/// between the counts at the ends, grown first towards the end.
fn fitting(widths: &[usize], at: usize, columns: usize) -> Range<usize> {
    let all: usize = widths.iter().sum::<usize>() + GAP * widths.len().saturating_sub(1);
    if all <= columns {
        return 0..widths.len();
    }
    let room = columns.saturating_sub(2 * MORE_COLUMNS);
    let (mut fits, mut used) = (at..at + 1, widths[at]);
    loop {
        let next = widths
            .get(fits.end)
            .filter(|width| used + GAP + **width <= room);
        let before =
            (fits.start.checked_sub(1)).filter(|index| used + GAP + widths[*index] <= room);
        match (next, before) {
            (Some(width), _) => {
                used += GAP + width;
                fits.end += 1;
            }
            (None, Some(index)) => {
                used += GAP + widths[index];
                fits.start = index;
            }
            (None, None) => return fits,
        }
    }
}

/// What tells a thread that waits for the user, or a resolved one, apart.
fn mark(tab: &ThreadTab) -> Vec<Span<'static>> {
    match (tab.waits, tab.resolved) {
        (true, _) => vec![Span::styled("? ", theme::tone(Tone::Attention))],
        (false, true) => vec![Span::styled("✔ ", theme::dim())],
        (false, false) => Vec::new(),
    }
}

fn label(
    mark: Vec<Span<'static>>,
    name: &str,
    palette: Palette,
    shown: bool,
) -> Vec<Span<'static>> {
    let style = match shown {
        true => palette.selected(),
        false => theme::dim(),
    };
    let mut spans = vec![Span::styled(" ", style)];
    spans.extend(mark.into_iter().map(|mark| {
        let style = style.patch(mark.style);
        mark.style(style)
    }));
    spans.push(Span::styled(format!("{name} "), style));
    spans
}

#[cfg(test)]
mod tests;
