use std::ops::Range;

use pulldown_cmark::{Event, Tag};

use crate::{Current, Query, Refusal};

const OPEN: &str = "[[";
const CLOSE: &str = "]]";

/// What a reference in text names: one entity or a set, or a current
/// entity of the writer's.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Referent {
    Query(Query),
    Current(Current),
}

impl Referent {
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        match Current::parse(text) {
            Some(current) => current.map(Self::Current),
            None => Query::parse(text).map(Self::Query),
        }
    }
}

/// A `[[selector]]` in text: the selector as written between the brackets,
/// and what it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    pub selector: String,
    pub referent: Referent,
}

/// Each distinct reference in `text`, in the order it first appears; a
/// refusal of the first whose selector names nothing.
pub fn references(text: &str) -> Result<Vec<Written>, Refusal> {
    let mut written: Vec<Written> = Vec::new();
    for (_, selector) in reference_spans(text) {
        if written.iter().any(|known| known.selector == selector) {
            continue;
        }
        written.push(Written {
            selector: selector.to_owned(),
            referent: Referent::parse(selector)?,
        });
    }
    Ok(written)
}

/// Each `[[selector]]` in `text` outside Markdown code, with its byte range
/// and the selector it encloses. A selector is nonempty and holds no
/// whitespace and no bracket, so other bracketed text is no reference, and
/// one a backslash escapes, as `\[[selector]]`, is text.
pub fn reference_spans(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    (bracketed_spans(text).filter(|bracketed| !bracketed.escaped))
        .map(|bracketed| (bracketed.span, bracketed.selector))
}

/// A `[[selector]]` outside Markdown code: its byte range, the backslash
/// that escapes it included, and the selector it encloses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bracketed<'a> {
    pub span: Range<usize>,
    pub selector: &'a str,
    /// A backslash before it makes it text, as Markdown's escape does.
    pub escaped: bool,
}

/// Each `[[selector]]` in `text` outside Markdown code, escaped or not.
pub fn bracketed_spans(text: &str) -> impl Iterator<Item = Bracketed<'_>> {
    let code = code_ranges(text);
    let mut at = 0;
    std::iter::from_fn(move || {
        while let Some(found) = text[at..].find(OPEN) {
            let start = at + found;
            if let Some(range) = code.iter().find(|range| range.contains(&start)) {
                at = range.end;
                continue;
            }
            match reference_at(&text[start..]) {
                Some(reference) => {
                    at = start + reference.len();
                    let selector = &reference[OPEN.len()..reference.len() - CLOSE.len()];
                    let escaped = escaped_at(text, start);
                    let from = if escaped { start - 1 } else { start };
                    return Some(Bracketed {
                        span: from..at,
                        selector,
                        escaped,
                    });
                }
                None => at = start + 1,
            }
        }
        None
    })
}

/// Whether an odd run of backslashes ends just before `at`, which escapes
/// the character there.
fn escaped_at(text: &str, at: usize) -> bool {
    let backslashes = text[..at].bytes().rev().take_while(|byte| *byte == b'\\');
    backslashes.count() % 2 == 1
}

/// The reference that starts `text`, brackets included.
fn reference_at(text: &str) -> Option<&str> {
    let inner = text.strip_prefix(OPEN)?;
    let end = inner.find(|c: char| c.is_whitespace() || c == '[' || c == ']')?;
    (end > 0 && inner[end..].starts_with(CLOSE)).then(|| &text[..OPEN.len() + end + CLOSE.len()])
}

/// The byte ranges of `text` that Markdown reads as code: code spans,
/// fenced code blocks and indented code blocks.
fn code_ranges(text: &str) -> Vec<Range<usize>> {
    let parser = pulldown_cmark::Parser::new(text).into_offset_iter();
    (parser.filter_map(|(event, range)| match event {
        Event::Code(_) | Event::Start(Tag::CodeBlock(_)) => Some(range),
        _ => None,
    }))
    .collect()
}

#[cfg(test)]
mod tests;
