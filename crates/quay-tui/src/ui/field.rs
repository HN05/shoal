use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar as _, UnicodeWidthStr as _};

use super::theme;

/// A text field as it shows: its lines, and where its cursor is among them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldView {
    pub lines: Vec<Line<'static>>,
    /// The cursor's line and column.
    pub cursor: (usize, usize),
}

/// The field of `text` after `prompt`, with the cursor at the byte offset
/// `cursor`, or at the end when that lies past it, in at most `max_rows`
/// lines of `columns`: those that end at the cursor's when it has more,
/// and always the cursor's. An empty field shows `placeholder`.
pub fn field(
    text: &str,
    cursor: usize,
    placeholder: &str,
    prompt: &Span<'static>,
    columns: usize,
    max_rows: usize,
) -> FieldView {
    let indent = prompt.content.width();
    let room = columns.saturating_sub(indent).max(1);
    if text.is_empty() {
        let hint = Span::styled(placeholder.to_owned(), theme::dim());
        return FieldView {
            lines: vec![Line::from(vec![prompt.clone(), hint])],
            cursor: (0, indent),
        };
    }
    let cursor = within(text, cursor);
    let rows = rows(text, room);
    let cursor_row = (rows.iter())
        .rposition(|row| row.start <= cursor)
        .unwrap_or_default();
    let max_rows = max_rows.max(1);
    let first = (cursor_row + 1).saturating_sub(max_rows);
    let shown = &rows[first..rows.len().min(first + max_rows)];
    let lines = (shown.iter().enumerate())
        .map(|(index, row)| {
            let lead = match first + index {
                0 => prompt.clone(),
                _ => Span::raw(" ".repeat(indent)),
            };
            Line::from(vec![lead, Span::raw(text[row.clone()].to_owned())])
        })
        .collect();
    let column = text[rows[cursor_row].start..cursor].width();
    FieldView {
        lines,
        cursor: (cursor_row - first, indent + column),
    }
}

/// The offset in `text` nearest before `cursor`: its end for a cursor past
/// it, which is how the shell names the end of a field it has not measured.
fn within(text: &str, cursor: usize) -> usize {
    let mut cursor = cursor.min(text.len());
    while !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    cursor
}

/// The byte range of each line `text` takes at `columns`: a line breaks at
/// its `\n`, else after its last space that fits, else where it is full.
fn rows(text: &str, columns: usize) -> Vec<std::ops::Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0;
    let mut used = 0;
    let mut last_space = None;
    for (index, character) in text.char_indices() {
        if character == '\n' {
            rows.push(start..index);
            (start, used, last_space) = (index + 1, 0, None);
            continue;
        }
        let wide = character.width().unwrap_or(0);
        if used + wide > columns {
            let end = last_space.map_or(index, |space: usize| space + 1);
            rows.push(start..end);
            used = text[end..index].width();
            (start, last_space) = (end, None);
        }
        if character == ' ' {
            last_space = Some(index);
        }
        used += wide;
    }
    rows.push(start..text.len());
    rows
}

#[cfg(test)]
mod tests;
