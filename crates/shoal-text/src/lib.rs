//! Cutting text to a length in bytes or terminal columns, keeping whole
//! grapheme clusters, and trimming it.
use std::borrow::Cow;

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub const MARK: char = '…';

pub fn cut_bytes(text: String, max: usize) -> String {
    cut(text, usize::MAX, max)
}

pub fn cut_width(text: String, columns: usize) -> String {
    cut(text, columns, usize::MAX)
}

pub fn cut(text: String, columns: usize, bytes: usize) -> String {
    if width(&text) <= columns && text.len() <= bytes {
        return text;
    }
    match (columns.checked_sub(1), bytes.checked_sub(MARK.len_utf8())) {
        (Some(columns), Some(bytes)) => marked(prefix(&text, columns, bytes)),
        _ => prefix(&text, columns, bytes).to_owned(),
    }
}

pub fn prefix_bytes(text: &str, max: usize) -> &str {
    prefix(text, usize::MAX, max)
}

pub fn cut_middle(text: &str, max: usize) -> Cow<'_, str> {
    if text.len() <= max {
        return text.into();
    }
    let kept = max.saturating_sub(MARK.len_utf8()) / 2;
    let start = prefix_bytes(text, kept);
    let end = suffix_bytes(text, kept).trim_start_matches([' ', '\t']);
    format!("{}{end}", marked(start)).into()
}

/// `text` without its leading blank lines and trailing whitespace. Its
/// first line keeps its indentation, which can make it Markdown code.
pub fn blank_lines_trimmed(text: &str) -> &str {
    let text = text.trim_end();
    let first = text.len() - text.trim_start().len();
    let line = text[..first].rfind('\n').map_or(0, |newline| newline + 1);
    &text[line..]
}

pub fn width(text: &str) -> usize {
    text.graphemes(true).map(UnicodeWidthStr::width).sum()
}

pub fn pad(text: &str, columns: usize) -> String {
    let padding = columns.saturating_sub(width(text));
    format!("{text}{}", " ".repeat(padding))
}

fn prefix(text: &str, columns: usize, bytes: usize) -> &str {
    let mut used = 0;
    let end = (text.grapheme_indices(true))
        .find(|(start, grapheme)| {
            used += grapheme.width();
            used > columns || start + grapheme.len() > bytes
        })
        .map_or(text.len(), |(start, _)| start);
    &text[..end]
}

fn suffix_bytes(text: &str, max: usize) -> &str {
    let start = (text.grapheme_indices(true).rev())
        .find(|(start, _)| text.len() - start > max)
        .map_or(0, |(start, grapheme)| start + grapheme.len());
    &text[start..]
}

fn marked(kept: &str) -> String {
    format!("{}{MARK}", kept.trim_end())
}

#[cfg(test)]
mod tests;
