use quay_core::views::sidebar::{PrState, Project, Sidebar, ThreadRow};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};
use unicode_width::UnicodeWidthStr as _;

use super::{Palette, text, theme, thread::status::glyph};

/// A line of the sidebar the cursor can be on.
#[derive(Debug, Clone, Copy)]
pub enum Row<'a> {
    Project(&'a Project),
    Thread(&'a ThreadRow),
}

/// The sidebar's rows in the order it lists them: each project, then its
/// threads.
pub fn rows(sidebar: &Sidebar) -> Vec<Row<'_>> {
    (sidebar.projects.iter())
        .flat_map(|project| {
            let threads = project.threads.iter().map(Row::Thread);
            std::iter::once(Row::Project(project)).chain(threads)
        })
        .collect()
}

/// Draw the sidebar with the cursor on the row `cursor`, when it has the
/// keys.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    sidebar: &Sidebar,
    cursor: Option<usize>,
    palette: Palette,
) {
    fill(frame, area, palette);
    let area = Rect {
        y: area.y + 1,
        height: area.height.saturating_sub(1),
        ..area
    };
    let columns = area.width.saturating_sub(1) as usize;
    let rows = rows(sidebar);
    let mut lines = vec![heading(sidebar), Line::default()];
    let header_rows = lines.len();
    for (index, row) in rows.iter().enumerate() {
        let line = row_line(row, cursor == Some(index), palette, columns);
        lines.push(line);
    }
    // Keep the cursor's row on screen, above the keys.
    let height = area.height.saturating_sub(2) as usize;
    let cursor_line = header_rows + cursor.unwrap_or_default();
    let first = (cursor_line + 1).saturating_sub(height);
    let shown: Vec<_> = lines.into_iter().skip(first).take(height).collect();
    frame.render_widget(Paragraph::new(shown), area);
    if cursor.is_some() {
        let foot = Rect {
            y: area.bottom().saturating_sub(1),
            height: 1.min(area.height),
            ..area
        };
        frame.render_widget(keys(), foot);
    }
}

/// The line of `row` in `columns` and a column of margin, on the fill of
/// the cursor's row or of the thread that shows.
fn row_line(row: &Row<'_>, on_cursor: bool, palette: Palette, columns: usize) -> Line<'static> {
    let (line, open) = match row {
        Row::Project(project) => (project_line(project, on_cursor, columns), false),
        Row::Thread(thread) => (thread_line(thread, on_cursor, columns), thread.selected),
    };
    let fill = match (on_cursor, open) {
        (true, _) => palette.raised,
        (false, true) => palette.band,
        (false, false) => None,
    };
    filled(line, columns + 1, fill)
}

/// The keys that act on the threads, each before what it does.
fn keys() -> Line<'static> {
    let keys = [
        ("j k", "move"),
        ("l", "open"),
        ("n", "new"),
        ("o", "issues"),
    ];
    let mut spans = vec![Span::raw(" ")];
    for (key, does) in keys {
        spans.push(Span::raw(key));
        spans.push(Span::styled(format!(" {does}  "), theme::dim()));
    }
    Line::from(spans)
}

/// `line` over `fill` to `columns`, or as it is without one.
fn filled(
    mut line: Line<'static>,
    columns: usize,
    fill: Option<ratatui::style::Color>,
) -> Line<'static> {
    let Some(fill) = fill else {
        return line;
    };
    let room = columns.saturating_sub(line.width());
    line.push_span(Span::raw(" ".repeat(room)));
    line.patch_style(Style::new().bg(fill))
}

/// Fill `area` as a panel beside the main view.
fn fill(frame: &mut Frame, area: Rect, palette: Palette) {
    if let Some(panel) = palette.panel {
        frame.render_widget(Block::new().style(Style::new().bg(panel)), area);
    }
}

fn heading(sidebar: &Sidebar) -> Line<'static> {
    let mut spans = vec![Span::styled(" Quay", theme::bold())];
    if !sidebar.filter.is_empty() {
        spans.push(Span::styled(
            format!("  /{}", sidebar.filter),
            theme::accent(),
        ));
    }
    Line::from(spans)
}

fn project_line(project: &Project, on_cursor: bool, columns: usize) -> Line<'static> {
    let fold = if project.expanded { "▾" } else { "▸" };
    let name = text::truncate(&project.name, columns.saturating_sub(3));
    Line::from(vec![
        cursor_mark(on_cursor),
        Span::styled(format!("{fold} {name}"), theme::dim().patch(theme::bold())),
    ])
}

fn thread_line(thread: &ThreadRow, on_cursor: bool, columns: usize) -> Line<'static> {
    let indent = " ".repeat(thread.depth * 2);
    let mark = Span::styled(glyph(thread.status), theme::tone(thread.status.tone()));
    let badge = thread.pr.as_ref().map(|pr| {
        let color = match pr.state {
            PrState::Open => Color::Green,
            PrState::Merged => Color::Magenta,
            PrState::Closed => Color::Red,
            PrState::Unknown => Color::Reset,
        };
        Span::styled(format!(" {}", pr.text), Style::new().fg(color))
    });
    let activity = Span::styled(format!(" {}", thread.activity), theme::dim());
    let tail = badge.as_ref().map_or(0, |badge| badge.content.width()) + activity.content.width();
    let room = columns.saturating_sub(1 + indent.len() + 2 + tail);
    let title = text::truncate(&thread.title, room);
    let gap = room.saturating_sub(title.width());
    let title_style = match (thread.selected, thread.pending || thread.stale.is_some()) {
        (true, _) => theme::accent().patch(theme::bold()),
        (false, true) => theme::dim(),
        (false, false) => Style::new(),
    };
    let mut spans = vec![
        cursor_mark(on_cursor),
        Span::raw(indent),
        mark,
        Span::raw(" "),
        Span::styled(title, title_style),
        Span::raw(" ".repeat(gap)),
    ];
    spans.extend(badge);
    spans.push(activity);
    Line::from(spans)
}

fn cursor_mark(on_cursor: bool) -> Span<'static> {
    match on_cursor {
        true => Span::styled("›", theme::accent().patch(theme::bold())),
        false => Span::raw(" "),
    }
}
