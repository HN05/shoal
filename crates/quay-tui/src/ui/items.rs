use quay_core::views::{
    items::{ItemRow, ItemsView},
    status::Tone,
};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::Style,
    text::{Line, Span},
    widgets::Paragraph,
};

use super::{Palette, footer, text, theme};
use crate::shell::ItemsState;

const INDENT: &str = "  ";

const HINTS: &[(&str, &str)] = &[
    ("j k", "move"),
    ("enter", "go to its thread"),
    ("o", "open"),
    ("s", "start a thread on it"),
    ("n", "new thread"),
    ("h", "threads"),
];

/// The rows of `view` in the order they show: the issues, then the PRs.
pub fn rows(view: &ItemsView) -> impl Iterator<Item = &ItemRow> {
    view.issues.iter().chain(&view.prs)
}

/// Draw a repository's open issues and PRs, with the row at the cursor
/// marked and kept in view.
pub fn draw(frame: &mut Frame, area: Rect, view: &ItemsView, state: &ItemsState, palette: Palette) {
    let columns = area.width as usize;
    let [head, _, body, _, foot] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);
    frame.render_widget(title(view), head);
    let listed = list(view, state.cursor, palette, columns);
    let height = body.height as usize;
    let first = listed.cursor_end.saturating_sub(height);
    let shown: Vec<_> = (listed.lines.into_iter().skip(first))
        .take(height)
        .collect();
    frame.render_widget(Paragraph::new(shown), body);
    let keys = footer::line(footer::normal(palette), HINTS, &view.read, columns);
    frame.render_widget(keys, foot);
}

fn title(view: &ItemsView) -> Line<'static> {
    Line::from(vec![
        Span::styled(view.repository.clone(), theme::bold()),
        Span::styled(" issues and PRs", theme::dim()),
    ])
}

/// The lines of a list, and the line after the last of the cursor's row.
struct Listed {
    lines: Vec<Line<'static>>,
    cursor_end: usize,
}

/// What `view` lists at `columns`: why it may be wrong, then its issues
/// and its PRs under their headings.
fn list(view: &ItemsView, cursor: usize, palette: Palette, columns: usize) -> Listed {
    let mut listed = Listed {
        lines: problems(view),
        cursor_end: 0,
    };
    let mut index = 0;
    for (heading, rows) in [("Issues", &view.issues), ("PRs", &view.prs)] {
        if !listed.lines.is_empty() {
            listed.lines.push(Line::default());
        }
        listed
            .lines
            .push(Line::styled(heading, theme::dim().patch(theme::bold())));
        if rows.is_empty() {
            listed
                .lines
                .push(Line::styled(format!("{INDENT}None open"), theme::dim()));
        }
        for row in rows {
            (listed.lines).extend(item_lines(row, index == cursor, palette, columns));
            if index == cursor {
                listed.cursor_end = listed.lines.len();
            }
            index += 1;
        }
    }
    listed
}

fn problems(view: &ItemsView) -> Vec<Line<'static>> {
    let error = view.error.iter().map(|error| {
        Line::from(vec![
            Span::styled("✗ ", theme::tone_danger()),
            Span::raw(error.clone()),
        ])
    });
    let stale =
        (view.stale.iter()).map(|stale| Line::styled(stale.clone(), theme::tone(Tone::Attention)));
    error.chain(stale).collect()
}

/// An item's row: its number, title and labels, then what Shoal does about
/// it. The one the cursor is on shows after a bar, on a fill.
fn item_lines(
    row: &ItemRow,
    on_cursor: bool,
    palette: Palette,
    columns: usize,
) -> Vec<Line<'static>> {
    let mut labels = row.labels.join(" ");
    if row.draft {
        labels = format!("draft {labels}").trim_end().to_owned();
    }
    let number = format!("{} ", row.number);
    let fixed = INDENT.len() + text::width(&[Span::raw(number.clone())]);
    let labels = text::truncate(&labels, columns.saturating_sub(fixed) / 3);
    let labels_width = text::width(&[Span::raw(labels.clone())]);
    let room = columns.saturating_sub(fixed + labels_width + 2);
    let title = text::truncate(&row.title, room);
    let gap =
        columns.saturating_sub(fixed + text::width(&[Span::raw(title.clone())]) + labels_width);
    let lead = || match on_cursor {
        true => Span::styled("▌ ", theme::accent()),
        false => Span::raw(INDENT),
    };
    let head = Line::from(vec![
        lead(),
        Span::styled(number, theme::dim()),
        Span::raw(title),
        Span::raw(" ".repeat(gap)),
        Span::styled(labels, theme::dim()),
    ]);
    let does = row.shoal.iter().map(|does| {
        let does = text::truncate(does, columns.saturating_sub(INDENT.len() + 2));
        let does = Span::styled(format!("  {does}"), theme::tone(Tone::Active));
        Line::from(vec![lead(), does])
    });
    std::iter::once(head)
        .chain(does)
        .map(|line| filled(line, on_cursor, palette, columns))
        .collect()
}

fn filled(
    mut line: Line<'static>,
    on_cursor: bool,
    palette: Palette,
    columns: usize,
) -> Line<'static> {
    match (on_cursor, palette.band) {
        (true, Some(band)) => {
            let gap = columns.saturating_sub(line.width());
            line.push_span(Span::raw(" ".repeat(gap)));
            line.patch_style(Style::new().bg(band))
        }
        _ => line,
    }
}

#[cfg(test)]
mod tests;
