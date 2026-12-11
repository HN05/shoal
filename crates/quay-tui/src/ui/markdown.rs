use ratatui::{
    style::{Modifier, Style},
    text::{Line, Span},
};
use unicode_width::UnicodeWidthStr as _;

use super::text::{truncate, width, wrap};
use crate::markdown::{Block, Inline, ListItem, plain_text};

const CODE: Style = Style::new().fg(ratatui::style::Color::Yellow);

/// Draws markdown at `columns`, every line starting with `indent`.
pub fn markdown(blocks: &[Block], columns: usize, indent: &[Span<'static>]) -> Vec<Line<'static>> {
    markdown_with(blocks, columns, indent, indent)
}

/// Draws markdown at `columns`, the first line starting with `first` and
/// the others with `rest`, such as a bullet and a hanging indent.
pub fn markdown_with(
    blocks: &[Block],
    columns: usize,
    first: &[Span<'static>],
    rest: &[Span<'static>],
) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let within = Within {
        columns,
        first,
        rest,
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
            columns: self.columns,
            first: &first,
            rest: &rest,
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
        1 => Style::new().bold().underlined(),
        _ => Style::new().bold(),
    }
}

/// The lines of a code block, each cut to the width.
fn code(text: &str, within: Within<'_>) -> Vec<Line<'static>> {
    let line = |(number, code): (usize, &str)| {
        let prefix = if number == 0 {
            within.first
        } else {
            within.rest
        };
        let mut spans = prefix.to_vec();
        spans.push(Span::raw("  "));
        let room = within.columns.saturating_sub(width(&spans));
        let code = truncate(&code.replace('\t', "    "), room);
        spans.push(Span::styled(code, CODE));
        Line::from(spans)
    };
    text.split('\n').enumerate().map(line).collect()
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

/// The rows of a table, its cells apart by a bar.
fn table(
    header: &[Vec<Inline>],
    rows: &[Vec<Vec<Inline>>],
    within: Within<'_>,
) -> Vec<Line<'static>> {
    let row = |cells: &[Vec<Inline>], style: Style| {
        let mut spans = Vec::new();
        for (index, cell) in cells.iter().enumerate() {
            if index > 0 {
                spans.push(Span::styled(" │ ", Style::new().dark_gray()));
            }
            spans.extend(inlines(cell, style));
        }
        spans
    };
    let below = Within {
        first: within.rest,
        ..within
    };
    let mut lines = within.wrap(&row(header, Style::new().bold()));
    for cells in rows {
        lines.extend(below.wrap(&row(cells, Style::new())));
    }
    lines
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
