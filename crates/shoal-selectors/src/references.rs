use std::ops::Range;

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
/// whitespace and no bracket, so other bracketed text is no reference.
pub fn reference_spans(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        while at < text.len() {
            let rest = &text[at..];
            if rest.starts_with('`') {
                at += code_len(rest);
                continue;
            }
            if let Some(found) = reference_at(rest) {
                let span = at..at + found.len();
                at = span.end;
                return Some((span, &found[OPEN.len()..found.len() - CLOSE.len()]));
            }
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
        None
    })
}

/// The reference that starts `text`, brackets included.
fn reference_at(text: &str) -> Option<&str> {
    let inner = text.strip_prefix(OPEN)?;
    let end = inner.find(|c: char| c.is_whitespace() || c == '[' || c == ']')?;
    (end > 0 && inner[end..].starts_with(CLOSE)).then(|| &text[..OPEN.len() + end + CLOSE.len()])
}

/// The length of the code span that starts `text` with a run of backticks,
/// through the next run of as many: the run alone where none closes it.
fn code_len(text: &str) -> usize {
    let fence = text.len() - text.trim_start_matches('`').len();
    let mut at = fence;
    while let Some(found) = text[at..].find('`') {
        let start = at + found;
        let run = text[start..].len() - text[start..].trim_start_matches('`').len();
        if run == fence {
            return start + run;
        }
        at = start + run;
    }
    fence
}

#[cfg(test)]
mod tests;
