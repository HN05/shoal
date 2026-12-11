mod diff;

use std::ops::Range;

use quay_core::views::{
    panel::{Content, FileRow, Loadable, Panel, PreviewRow},
    sidebar::PrState,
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
use crate::{panel::rows, shell::PanelState};

const INDENT: &str = "  ";

/// The blank lines that end a card.
const GAP_AFTER_CARD: usize = 1;

/// What a tab shows.
struct Shown {
    lines: Vec<Line<'static>>,
    /// The lines of the row the cursor is on, in a tab whose rows open.
    marked: Option<Range<usize>>,
}

impl Shown {
    fn plain(lines: Vec<Line<'static>>) -> Self {
        Self {
            lines,
            marked: None,
        }
    }

    /// The `cards` one under the other, each as [`card`] makes it, of
    /// which the one at `cursor` is marked.
    fn cards(cards: impl Iterator<Item = Vec<Line<'static>>>, cursor: usize) -> Self {
        let mut shown = Self::plain(Vec::new());
        for (index, card) in cards.enumerate() {
            let start = shown.lines.len();
            if index == cursor {
                shown.marked = Some(start..start + card.len().saturating_sub(GAP_AFTER_CARD));
            }
            shown.lines.extend(card);
        }
        shown
    }

    /// The first line to show in `height` rows: the one `scroll` names,
    /// or the nearest that shows the row the cursor is on, or as much of
    /// it as fits.
    fn first(&self, scroll: usize, height: usize) -> usize {
        let first = scroll.min(self.lines.len().saturating_sub(height));
        match &self.marked {
            Some(marked) => {
                let from_its_start = marked.start;
                let to_its_end = marked.end.saturating_sub(height);
                first.clamp(
                    from_its_start.min(to_its_end),
                    from_its_start.max(to_its_end),
                )
            }
            None => first,
        }
    }
}

/// Draw `panel` under `title` in place of the thread: its tabs, what the
/// open one shows from where `state` scrolled it, and its keys. Returns
/// the line it shows first.
pub fn draw(
    frame: &mut Frame,
    area: Rect,
    title: Option<Line<'static>>,
    panel: &Panel,
    state: &PanelState,
    palette: Palette,
) -> usize {
    let columns = area.width as usize;
    let [head, _, tabs, _, body, _, foot] = Layout::vertical([
        Constraint::Length(u16::from(title.is_some())),
        Constraint::Length(u16::from(title.is_some())),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);
    if let Some(title) = title {
        frame.render_widget(title, head);
    }
    frame.render_widget(bar(panel, palette), tabs);
    let cursor = state.cursor.min(rows(&panel.content).saturating_sub(1));
    let shown = shown(&panel.content, cursor, palette, columns);
    let first = shown.first(state.scroll, body.height as usize);
    let lines: Vec<_> = (shown.lines.into_iter().skip(first))
        .take(body.height as usize)
        .collect();
    frame.render_widget(Paragraph::new(lines), body);
    let keys = footer::line(
        footer::normal(palette),
        &hints(panel),
        &summary(panel),
        columns,
    );
    frame.render_widget(keys, foot);
    first
}

/// The panel's tabs on one line, the open one marked.
fn bar(panel: &Panel, palette: Palette) -> Line<'static> {
    let mut spans = Vec::new();
    for tab in &panel.tabs {
        let style = match tab.selected {
            true => palette.selected(),
            false => theme::dim(),
        };
        spans.push(Span::styled(format!(" {} ", tab.label), style));
        spans.push(Span::raw("  "));
    }
    Line::from(spans)
}

/// The keys that act on what `panel` shows.
fn hints(panel: &Panel) -> Vec<(&'static str, &'static str)> {
    let mut hints = match rows(&panel.content) {
        0 => vec![("j k", "scroll")],
        _ => vec![("j k", "move"), ("enter", "open")],
    };
    hints.push(("gt", "next tab"));
    if panel.reload.is_some() {
        hints.push(("r", "reload"));
    }
    hints.push(("esc", "close"));
    hints
}

/// What the open tab holds, in a few words.
fn summary(panel: &Panel) -> String {
    match &panel.content {
        Content::Diff(Loadable::Loaded(diff)) => diff.summary.clone(),
        _ => String::new(),
    }
}

/// What `content` shows at `columns`, with the row at `cursor` marked
/// where its rows can be opened.
fn shown(content: &Content, cursor: usize, palette: Palette, columns: usize) -> Shown {
    match content {
        Content::Diff(diff) => Shown::plain(loaded(diff, |diff| match diff.files.is_empty() {
            true => vec![note("No changes against the base")],
            false => diff::lines(diff, columns),
        })),
        Content::Files(files) => Shown::plain(loaded(files, |files| match files.is_empty() {
            true => vec![note("No files were handed back")],
            false => files.iter().map(|file| file_line(file, columns)).collect(),
        })),
        Content::Preview(Loadable::Loaded(previews)) if !previews.is_empty() => {
            let cards = (previews.iter().enumerate())
                .map(|(index, row)| preview_lines(row, index == cursor, palette, columns));
            Shown::cards(cards, cursor)
        }
        Content::Preview(previews) => {
            Shown::plain(loaded(previews, |_| vec![note("No demo runs")]))
        }
        Content::Pr(cards) if cards.is_empty() => Shown::plain(vec![note("The space links no PR")]),
        Content::Pr(cards) => {
            let cards = (cards.iter().enumerate())
                .map(|(index, card)| pr_lines(card, index == cursor, palette, columns));
            Shown::cards(cards, cursor)
        }
        Content::Unavailable(reason) => Shown::plain(vec![note(reason)]),
    }
}

/// What a tab that reads its content shows: the content once read, and
/// else that it reads or why it could not.
fn loaded<T>(
    load: &Loadable<T>,
    show: impl FnOnce(&T) -> Vec<Line<'static>>,
) -> Vec<Line<'static>> {
    match load {
        Loadable::Loading => vec![note("Reading…")],
        Loadable::Loaded(value) => show(value),
        Loadable::Failed(reason) => vec![Line::from(vec![
            Span::styled(format!("{INDENT}✗ "), theme::tone_danger()),
            Span::raw(reason.clone()),
        ])],
    }
}

fn note(text: &str) -> Line<'static> {
    Line::styled(format!("{INDENT}{text}"), theme::dim())
}

fn file_line(file: &FileRow, columns: usize) -> Line<'static> {
    let about = format!("{} · {}", file.size, file.added);
    let title = file.title.as_ref().map(|title| format!("  {title}"));
    let room = columns.saturating_sub(INDENT.len() + about.len() + 2);
    let name = text::truncate(&file.name, room);
    let title = text::truncate(
        &title.unwrap_or_default(),
        room.saturating_sub(text::width(&[Span::raw(name.clone())])),
    );
    let used = INDENT.len() + text::width(&[Span::raw(name.clone()), Span::raw(title.clone())]);
    let gap = columns.saturating_sub(used + text::width(&[Span::raw(about.clone())]));
    Line::from(vec![
        Span::raw(format!("{INDENT}{name}")),
        Span::styled(title, theme::dim()),
        Span::raw(" ".repeat(gap)),
        Span::styled(about, theme::dim()),
    ])
}

fn preview_lines(
    row: &PreviewRow,
    on_cursor: bool,
    palette: Palette,
    columns: usize,
) -> Vec<Line<'static>> {
    let mut head = vec![
        Span::styled(row.name.clone(), theme::bold()),
        Span::styled(format!("  {}", row.kind), theme::dim()),
    ];
    if let Some(machine) = &row.machine {
        head.push(Span::styled(format!(" on {machine}"), theme::dim()));
    }
    let mut lines = vec![Line::from(head)];
    if let Some(url) = &row.url {
        lines.push(Line::styled(url.clone(), theme::accent()));
    }
    if let Some(failure) = &row.failure {
        lines.push(Line::styled(failure.clone(), theme::tone_danger()));
    }
    card(lines, on_cursor, palette, columns)
}

fn pr_lines(
    pr: &quay_core::views::panel::PrCard,
    on_cursor: bool,
    palette: Palette,
    columns: usize,
) -> Vec<Line<'static>> {
    let (state, tone) = match pr.state {
        PrState::Open => ("open", Tone::Success),
        PrState::Merged => ("merged", Tone::Active),
        PrState::Closed => ("closed", Tone::Danger),
        PrState::Unknown => ("not read yet", Tone::Muted),
    };
    let mut lines = vec![Line::from(vec![
        Span::styled(pr.number.clone(), theme::dim()),
        Span::styled(format!(" {}", pr.title), theme::bold()),
    ])];
    let mut about = vec![Span::styled(state, theme::tone(tone))];
    if let Some(checks) = &pr.checks.summary {
        let tone = match (pr.checks.failed, pr.checks.pending) {
            (0, 0) => Tone::Success,
            (0, _) => Tone::Attention,
            _ => Tone::Danger,
        };
        about.push(Span::styled(" · ", theme::dim()));
        about.push(Span::styled(checks.clone(), theme::tone(tone)));
    }
    lines.push(Line::from(about));
    for failure in &pr.checks.failures {
        lines.push(Line::styled(format!("✗ {failure}"), theme::tone_danger()));
    }
    let problems = pr.conflict.iter().chain(&pr.errors);
    lines.extend(problems.map(|problem| Line::styled(problem.clone(), theme::tone_danger())));
    card(lines, on_cursor, palette, columns)
}

/// `lines` as one of a tab's rows that open, each cut to `columns`: after
/// a bar and on a fill for the one the cursor is on, and a blank line
/// after it.
fn card(
    lines: Vec<Line<'static>>,
    on_cursor: bool,
    palette: Palette,
    columns: usize,
) -> Vec<Line<'static>> {
    let room = columns.saturating_sub(INDENT.len());
    let row = |line: Line<'static>| {
        let mut spans = vec![match on_cursor {
            true => Span::styled("▌ ", theme::accent()),
            false => Span::raw(INDENT),
        }];
        match line.width() <= room {
            true => spans.extend(line.spans),
            false => spans.push(Span::styled(
                text::truncate(&line.to_string(), room),
                line.spans
                    .first()
                    .map(|span| span.style)
                    .unwrap_or_default(),
            )),
        }
        let row = Line::from(spans);
        match (on_cursor, palette.band) {
            (true, Some(band)) => {
                let gap = columns.saturating_sub(row.width());
                let mut row = row;
                row.push_span(Span::raw(" ".repeat(gap)));
                row.patch_style(Style::new().bg(band))
            }
            _ => row,
        }
    };
    (lines.into_iter().map(row))
        .chain(std::iter::repeat_n(Line::default(), GAP_AFTER_CARD))
        .collect()
}

#[cfg(test)]
mod tests;
