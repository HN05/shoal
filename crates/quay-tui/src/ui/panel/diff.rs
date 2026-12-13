use quay_core::views::{
    panel::{DiffFile, DiffLine, DiffView, LineKind},
    status::Tone,
};
use ratatui::{
    style::{Color, Style},
    text::{Line, Span},
};
use unicode_width::UnicodeWidthStr as _;

use crate::ui::{Palette, text, theme};

/// How many columns a tab takes.
const TAB: &str = "    ";

/// The files of `diff` at `columns`: each under its path and counts, its
/// hunks' lines after their numbers, a blank line between files.
pub fn lines(diff: &DiffView, palette: Palette, columns: usize) -> Vec<Line<'static>> {
    let digits = digits(diff);
    let mut lines = Vec::new();
    for file in &diff.files {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.push(heading(file, columns));
        if file.binary {
            lines.push(Line::styled("    Binary file", theme::dim()));
        }
        for hunk in &file.hunks {
            lines.push(Line::styled(
                text::truncate(&format!("  {}", hunk.header), columns),
                theme::accent().patch(theme::dim()),
            ));
            lines.extend(
                hunk.lines
                    .iter()
                    .map(|line| numbered(line, digits, palette, columns)),
            );
        }
    }
    lines
}

/// How many digits the largest line number of `diff` takes.
fn digits(diff: &DiffView) -> usize {
    let largest = (diff.files.iter())
        .flat_map(|file| &file.hunks)
        .flat_map(|hunk| &hunk.lines)
        .filter_map(|line| line.new.max(line.old))
        .max();
    largest.unwrap_or_default().to_string().len()
}

fn heading(file: &DiffFile, columns: usize) -> Line<'static> {
    let counts = format!(" +{} −{}", file.added, file.removed);
    let path = match &file.old_path {
        Some(old) => format!("{old} → {}", file.path),
        None => file.path.clone(),
    };
    let room = columns.saturating_sub(2 + counts.chars().count());
    Line::from(vec![
        Span::styled("• ", theme::dim()),
        Span::styled(text::truncate(&path, room), theme::bold()),
        Span::styled(format!(" +{}", file.added), theme::tone(Tone::Success)),
        Span::styled(format!(" −{}", file.removed), theme::tone(Tone::Danger)),
    ])
}

/// A line of a hunk: its number in the file it is in, the new one unless
/// it was removed, then its sign and its text, cut to `columns`. A changed
/// line is on its fill, which reaches across the columns.
fn numbered(line: &DiffLine, digits: usize, palette: Palette, columns: usize) -> Line<'static> {
    let (number, sign, tone, fill) = match line.kind {
        LineKind::Context => (line.new, ' ', Style::new(), None),
        LineKind::Added => (line.new, '+', theme::tone(Tone::Success), palette.added),
        LineKind::Removed => (line.old, '-', theme::tone(Tone::Danger), palette.removed),
    };
    let number = number.map(|number| number.to_string()).unwrap_or_default();
    let gutter = format!("  {number:>digits$} ");
    let room = columns.saturating_sub(gutter.len() + 2);
    let content = text::truncate(&line.text.replace('\t', TAB), room);
    match fill {
        Some(fill) => filled(gutter, sign, content, tone, fill, columns),
        None => Line::from(vec![
            Span::styled(gutter, theme::dim()),
            Span::styled(format!("{sign} {content}"), tone),
        ]),
    }
}

/// A changed line on `fill`: its sign in its tone, its text in the
/// terminal's own colour, which reads on the fill.
fn filled(
    gutter: String,
    sign: char,
    content: String,
    tone: Style,
    fill: Color,
    columns: usize,
) -> Line<'static> {
    let on_fill = Style::new().bg(fill);
    let rest = columns.saturating_sub(gutter.len() + 2 + content.width());
    Line::from(vec![
        Span::styled(gutter, theme::dim().patch(on_fill)),
        Span::styled(format!("{sign} "), tone.patch(on_fill)),
        Span::styled(format!("{content}{}", " ".repeat(rest)), on_fill),
    ])
}
