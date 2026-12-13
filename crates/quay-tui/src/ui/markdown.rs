use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use unicode_width::UnicodeWidthStr as _;

use super::{
    Palette,
    text::{truncate, width, wrap},
    theme,
};
use crate::markdown::{Block, Inline, ListItem, plain_text};

const CODE: Style = Style::new().fg(Color::Yellow);
/// The columns between two cells of a table, which its bar is amid.
const CELL_GAP: usize = 3;

/// Draws markdown at `columns`, every line starting with `indent`.
pub fn markdown(
    blocks: &[Block],
    palette: Palette,
    columns: usize,
    indent: &[Span<'static>],
) -> Vec<Line<'static>> {
    markdown_with(blocks, palette, columns, indent, indent)
}

/// Draws markdown at `columns`, the first line starting with `first` and
/// the others with `rest`, such as a bullet and a hanging indent.
pub fn markdown_with(
    blocks: &[Block],
    palette: Palette,
    columns: usize,
    first: &[Span<'static>],
    rest: &[Span<'static>],
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let within = Within {
        columns,
        first,
        rest,
        code_fill: palette.panel,
    };
    blocks_into(&mut lines, blocks, within, true);
    lines
}

/// Where a block's lines go: within `columns`, the first after `first`
/// and the others after `rest`.
#[derive(Clone, Copy)]
struct Within<'a> {
    columns: usize,
    first: &'a [Span<'static>],
    rest: &'a [Span<'static>],
    /// What fills a code block, where the terminal gives a fill.
    code_fill: Option<Color>,
}

impl Within<'_> {
    fn wrap(self, spans: &[Span<'static>]) -> Vec<Line<'static>> {
        wrap(spans, self.columns, self.first, self.rest)
    }

    /// Run `draw` with `first` and `rest` each followed by a span more.
    fn after<R>(
        self,
        first: Span<'static>,
        rest: Span<'static>,
        draw: impl FnOnce(Within<'_>) -> R,
    ) -> R {
        let first = [self.first, &[first]].concat();
        let rest = [self.rest, &[rest]].concat();
        draw(Within {
            first: &first,
            rest: &rest,
            ..self
        })
    }
}

/// Add the lines of `blocks`, with a line between them where `gaps`.
fn blocks_into(lines: &mut Vec<Line<'static>>, blocks: &[Block], within: Within<'_>, gaps: bool) {
    for (index, block) in blocks.iter().enumerate() {
        if index > 0 && gaps {
            lines.push(Line::from(within.rest.to_vec()));
        }
        let first = if index == 0 {
            within.first
        } else {
            within.rest
        };
        block_into(lines, block, Within { first, ..within }, gaps);
    }
}

fn block_into(lines: &mut Vec<Line<'static>>, block: &Block, within: Within<'_>, gaps: bool) {
    match block {
        Block::Paragraph(content) => lines.extend(within.wrap(&inlines(content, Style::new()))),
        Block::Heading { level, content } => {
            lines.extend(within.wrap(&inlines(content, heading(*level))));
        }
        Block::Code { text, .. } => lines.extend(code(text, within)),
        Block::Quote(blocks) => {
            let bar = Span::styled("│ ", Style::new().dark_gray());
            within.after(bar.clone(), bar, |within| {
                blocks_into(lines, blocks, within, gaps)
            });
        }
        Block::List { start, items } => list_into(lines, *start, items, within),
        Block::Table { header, rows } => lines.extend(table(header, rows, within)),
        Block::Rule => lines.push(rule(within)),
    }
}

fn heading(level: u8) -> Style {
    match level {
        1 | 2 => theme::accent().patch(theme::bold()),
        _ => theme::bold(),
    }
}

/// The lines of a code block, each cut to the width: on the fill, or
/// coloured and indented where the terminal gives none.
fn code(text: &str, within: Within<'_>) -> Vec<Line<'static>> {
    let line = |(number, code): (usize, &str)| {
        let prefix = if number == 0 {
            within.first
        } else {
            within.rest
        };
        let mut spans = prefix.to_vec();
        let room = within.columns.saturating_sub(width(&spans));
        let code = code.replace('\t', "    ");
        spans.push(match within.code_fill {
            Some(fill) => filled_code(&code, room, fill),
            None => Span::styled(
                format!("  {}", truncate(&code, room.saturating_sub(2))),
                CODE,
            ),
        });
        Line::from(spans)
    };
    text.split('\n').enumerate().map(line).collect()
}

fn filled_code(code: &str, columns: usize, fill: Color) -> Span<'static> {
    let code = truncate(code, columns.saturating_sub(2));
    let room = columns.saturating_sub(1 + code.width());
    let padded = format!(" {code}{}", " ".repeat(room));
    Span::styled(truncate(&padded, columns), Style::new().bg(fill))
}

/// Add the items of a list, each after its marker, numbered from `start`
/// when the list is ordered.
fn list_into(
    lines: &mut Vec<Line<'static>>,
    start: Option<u64>,
    items: &[ListItem],
    within: Within<'_>,
) {
    for (number, item) in items.iter().enumerate() {
        let marker = marker(start.map(|start| start + number as u64), item.checked);
        let hanging = Span::raw(" ".repeat(marker.width()));
        let marker = Span::styled(marker, Style::new().dark_gray());
        let first = if number == 0 {
            within.first
        } else {
            within.rest
        };
        (Within { first, ..within }).after(marker, hanging, |within| {
            blocks_into(lines, &item.blocks, within, false);
        });
    }
}

/// What starts a list item: its `number` or a dash, then its box when it
/// is a task.
fn marker(number: Option<u64>, checked: Option<bool>) -> String {
    let marker = match number {
        Some(number) => format!("{number}. "),
        // Not `•`, which marks the timeline's rows.
        None => "- ".to_owned(),
    };
    match checked {
        Some(true) => marker + "[x] ",
        Some(false) => marker + "[ ] ",
        None => marker,
    }
}

/// The rows of a table under its header: in columns where the widest
/// cells fit side by side, else each row wrapped, its cells apart by a bar.
fn table(
    header: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
    within: Within<'_>,
) -> Vec<Line<'static>> {
    let cells = |row: &[Vec<Inline>], style: Style| -> Vec<Vec<Span<'static>>> {
        (row.iter().map(|cell| on_one_line(inlines(cell, style)))).collect()
    };
    let header = cells(header, theme::bold());
    let rows: Vec<_> = (rows.iter().map(|row| cells(row, Style::new()))).collect();
    let widths = column_widths(std::iter::once(&header).chain(&rows));
    let lead = width(within.first).max(width(within.rest));
    let needed = widths.iter().sum::<usize>() + CELL_GAP * widths.len().saturating_sub(1);
    if lead + needed > within.columns {
        return flowing_table(&header, &rows, within);
    }
    let mut lines = vec![led(within.first, aligned(&header, &widths))];
    lines.push(led(within.rest, vec![header_rule(&widths)]));
    lines.extend((rows.iter()).map(|row| led(within.rest, aligned(row, &widths))));
    lines
}

fn column_widths<'a>(rows: impl Iterator<Item = &'a Vec<Vec<Span<'static>>>>) -> Vec<usize> {
    let mut widths: Vec<usize> = Vec::new();
    for row in rows {
        widths.resize(widths.len().max(row.len()), 0);
        for (column, cell) in row.iter().enumerate() {
            widths[column] = widths[column].max(width(cell));
        }
    }
    widths
}

/// The rule under a table's header, crossed where each bar stands.
fn header_rule(widths: &[usize]) -> Span<'static> {
    let columns: Vec<_> = (widths.iter().map(|width| "─".repeat(*width))).collect();
    Span::styled(columns.join("─┼─"), Style::new().dark_gray())
}

/// The cells of `row`, each as wide as its column, a bar between them.
fn aligned(row: &[Vec<Span<'static>>], widths: &[usize]) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    for (column, cell) in row.iter().enumerate() {
        if column > 0 {
            spans.push(bar());
        }
        spans.extend(cell.iter().cloned());
        let last = column + 1 == row.len();
        if !last {
            spans.push(Span::raw(" ".repeat(widths[column] - width(cell))));
        }
    }
    spans
}

fn flowing_table(
    header: &[Vec<Span<'static>>],
    rows: &[Vec<Vec<Span<'static>>>],
    within: Within<'_>,
) -> Vec<Line<'static>> {
    let row = |cells: &[Vec<Span<'static>>]| {
        let mut spans = Vec::new();
        for (index, cell) in cells.iter().enumerate() {
            if index > 0 {
                spans.push(bar());
            }
            spans.extend(cell.iter().cloned());
        }
        spans
    };
    let below = Within {
        first: within.rest,
        ..within
    };
    let mut lines = within.wrap(&row(header));
    for cells in rows {
        lines.extend(below.wrap(&row(cells)));
    }
    lines
}

fn bar() -> Span<'static> {
    Span::styled(" │ ", Style::new().dark_gray())
}

fn led(lead: &[Span<'static>], spans: Vec<Span<'static>>) -> Line<'static> {
    Line::from([lead.to_vec(), spans].concat())
}

/// `spans` with each line break as a space, as a table's cell holds them.
fn on_one_line(spans: Vec<Span<'static>>) -> Vec<Span<'static>> {
    (spans.into_iter())
        .map(|span| match span.content.contains('\n') {
            true => Span::styled(span.content.replace('\n', " "), span.style),
            false => span,
        })
        .collect()
}

fn rule(within: Within<'_>) -> Line<'static> {
    let mut spans = within.first.to_vec();
    let room = within.columns.saturating_sub(width(&spans)).min(40);
    spans.push(Span::styled("─".repeat(room), Style::new().dark_gray()));
    Line::from(spans)
}

fn inlines(content: &[Inline], style: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    for inline in content {
        match inline {
            Inline::Text(text) => spans.push(Span::styled(text.clone(), style)),
            Inline::Code(code) => spans.push(Span::styled(code.clone(), style.patch(CODE))),
            Inline::Emphasis(inner) => {
                spans.extend(inlines(inner, style.add_modifier(Modifier::ITALIC)))
            }
            Inline::Strong(inner) => {
                spans.extend(inlines(inner, style.add_modifier(Modifier::BOLD)))
            }
            Inline::Strikethrough(inner) => {
                spans.extend(inlines(inner, style.add_modifier(Modifier::CROSSED_OUT)));
            }
            Inline::Link { url, content } => {
                spans.extend(inlines(content, style.add_modifier(Modifier::UNDERLINED)));
                if plain_text(content) != *url {
                    spans.push(Span::styled(format!(" ({url})"), Style::new().dark_gray()));
                }
            }
            Inline::LineBreak => spans.push(Span::raw("\n")),
        }
    }
    spans
}

#[cfg(test)]
mod tests;
