use std::iter::Peekable;

use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Block {
    Paragraph(Vec<Inline>),
    Heading {
        level: u8,
        content: Vec<Inline>,
    },
    Code {
        language: Option<String>,
        text: String,
    },
    Quote(Vec<Block>),
    List {
        /// The first number of an ordered list.
        start: Option<u64>,
        items: Vec<ListItem>,
    },
    Table {
        header: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
    },
    Rule,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListItem {
    /// `Some` for a task list item.
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Inline {
    Text(String),
    Code(String),
    Emphasis(Vec<Inline>),
    Strong(Vec<Inline>),
    Strikethrough(Vec<Inline>),
    /// A link or an image, with its text or alt text.
    Link {
        url: String,
        content: Vec<Inline>,
    },
    LineBreak,
}

type Events<'a> = Peekable<Parser<'a>>;

pub fn parse(text: &str) -> Vec<Block> {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    blocks(&mut Parser::new_ext(text, options).peekable())
}

/// Concatenates the text of inlines, for search and plain-text UIs.
pub fn plain_text(inlines: &[Inline]) -> String {
    let mut text = String::new();
    for inline in inlines {
        match inline {
            Inline::Text(value) | Inline::Code(value) => text.push_str(value),
            Inline::Emphasis(content)
            | Inline::Strong(content)
            | Inline::Strikethrough(content)
            | Inline::Link { content, .. } => text.push_str(&plain_text(content)),
            Inline::LineBreak => text.push('\n'),
        }
    }
    text
}

fn is_inline(tag: &Tag) -> bool {
    matches!(
        tag,
        Tag::Emphasis
            | Tag::Strong
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::Link { .. }
            | Tag::Image { .. }
    )
}

/// Reads blocks until the end of the enclosing container, and consumes
/// that end.
fn blocks(events: &mut Events) -> Vec<Block> {
    let mut blocks = Vec::new();
    while let Some(event) = events.peek() {
        match event {
            Event::End(_) => {
                events.next();
                break;
            }
            Event::Rule => {
                events.next();
                blocks.push(Block::Rule);
            }
            Event::Start(tag) if !is_inline(tag) => {
                let Some(Event::Start(tag)) = events.next() else {
                    unreachable!("peeked a start");
                };
                blocks.extend(block(tag, events));
            }
            // A tight list item holds its text without a paragraph.
            _ => {
                let content = inlines(events);
                if content.is_empty() {
                    // An event inlines() does not take, such as a stray end.
                    events.next();
                } else {
                    blocks.push(Block::Paragraph(content));
                }
            }
        }
    }
    blocks
}

/// Reads the rest of a block whose start was consumed.
fn block(tag: Tag, events: &mut Events) -> Vec<Block> {
    let block = match tag {
        Tag::Paragraph => Block::Paragraph(inlines_until_end(events)),
        Tag::Heading { level, .. } => Block::Heading {
            level: level as u8,
            content: inlines_until_end(events),
        },
        Tag::BlockQuote(_) => Block::Quote(blocks(events)),
        Tag::CodeBlock(kind) => Block::Code {
            language: match kind {
                CodeBlockKind::Fenced(language) if !language.is_empty() => Some(
                    language
                        .split_whitespace()
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                ),
                _ => None,
            },
            text: raw_text(events),
        },
        Tag::HtmlBlock => Block::Paragraph(vec![Inline::Text(raw_text(events))]),
        Tag::List(start) => Block::List {
            start,
            items: list_items(events),
        },
        Tag::Table(_) => table(events),
        // Containers this parser does not enable keep their content.
        _ => return blocks(events),
    };
    vec![block]
}

fn inlines_until_end(events: &mut Events) -> Vec<Inline> {
    let content = inlines(events);
    events.next();
    content
}

/// Reads inlines until a block starts or any container ends. Leaves that
/// event for the caller.
fn inlines(events: &mut Events) -> Vec<Inline> {
    let mut content = Vec::new();
    let push_text = |content: &mut Vec<Inline>, text: &str| match content.last_mut() {
        Some(Inline::Text(last)) => last.push_str(text),
        _ => content.push(Inline::Text(text.to_owned())),
    };
    while let Some(event) = events.peek() {
        match event {
            Event::Start(tag) if is_inline(tag) => {}
            Event::Start(_) | Event::End(_) | Event::Rule => break,
            _ => {}
        }
        match events.next().expect("peeked an event") {
            Event::Start(tag) => {
                let inner = inlines_until_end(events);
                content.push(match tag {
                    Tag::Strong => Inline::Strong(inner),
                    Tag::Strikethrough => Inline::Strikethrough(inner),
                    Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. } => Inline::Link {
                        url: dest_url.into_string(),
                        content: inner,
                    },
                    _ => Inline::Emphasis(inner),
                });
            }
            Event::Text(text) | Event::Html(text) | Event::InlineHtml(text) => {
                push_text(&mut content, &text);
            }
            Event::Code(code) | Event::InlineMath(code) | Event::DisplayMath(code) => {
                content.push(Inline::Code(code.into_string()));
            }
            Event::SoftBreak => push_text(&mut content, " "),
            Event::HardBreak => content.push(Inline::LineBreak),
            Event::FootnoteReference(label) => push_text(&mut content, &format!("[^{label}]")),
            Event::TaskListMarker(_) | Event::End(_) | Event::Rule => {}
        }
    }
    content
}

/// The text of a code or HTML block, through its end.
fn raw_text(events: &mut Events) -> String {
    let mut text = String::new();
    for event in events.by_ref() {
        match event {
            Event::Text(part) | Event::Html(part) => text.push_str(&part),
            Event::End(_) => break,
            _ => {}
        }
    }
    text.truncate(text.trim_end_matches('\n').len());
    text
}

/// Reads the rest of a list item whose start was consumed. A loose
/// item, one a blank line parts from the next, holds its task marker
/// inside its first paragraph.
fn list_item(events: &mut Events) -> ListItem {
    let mut checked = task_marker(events);
    let mut first = Vec::new();
    if checked.is_none() && matches!(events.peek(), Some(Event::Start(Tag::Paragraph))) {
        events.next();
        checked = task_marker(events);
        first.push(Block::Paragraph(inlines_until_end(events)));
    }
    first.extend(blocks(events));
    ListItem {
        checked,
        blocks: first,
    }
}

/// Takes the task marker that comes next, if one does.
fn task_marker(events: &mut Events) -> Option<bool> {
    let Some(Event::TaskListMarker(checked)) = events.peek() else {
        return None;
    };
    let checked = *checked;
    events.next();
    Some(checked)
}

fn list_items(events: &mut Events) -> Vec<ListItem> {
    let mut items = Vec::new();
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::Item) => items.push(list_item(events)),
            Event::End(_) => break,
            _ => {}
        }
    }
    items
}

fn table(events: &mut Events) -> Block {
    let mut header = Vec::new();
    let mut rows = Vec::new();
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::TableHead) => header = table_cells(events),
            Event::Start(Tag::TableRow) => rows.push(table_cells(events)),
            Event::End(_) => break,
            _ => {}
        }
    }
    Block::Table { header, rows }
}

/// The cells of a head or row, through its end.
fn table_cells(events: &mut Events) -> Vec<Vec<Inline>> {
    let mut cells = Vec::new();
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::TableCell) => cells.push(inlines_until_end(events)),
            Event::End(_) => break,
            _ => {}
        }
    }
    cells
}

#[cfg(test)]
mod tests;
