//! A tool call's input or a tool result's output, whole when it is small and
//! otherwise as a preview that names where its file holds the rest.
use std::{ops::Range, path::PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    EventKind,
    json::{Json, content, unwrapped},
};

/// The most of a body's JSON that comes whole with its event, and the most
/// of its text a preview holds.
pub const INLINE: usize = 4 << 10;

/// A tool call's input, or a tool result's output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "body", rename_all = "snake_case")]
pub enum Body {
    /// All of it: an input's JSON, or an output's text as a string.
    Inline { value: Value },
    /// Its first lines, and where the event's file holds its JSON as the
    /// record wrote it. [`output_text`] reads an output's.
    Preview { head: String, range: Range<u64> },
    /// Its first lines, as the record gives them, and the session's file
    /// that holds all of it as text, where the tool kept a large output
    /// apart from its record.
    File { file: PathBuf, head: String },
}

impl Body {
    /// No input.
    pub(crate) const NULL: Self = Self::Inline { value: Value::Null };

    /// `input`, a call's input: whole when it is small.
    pub(crate) fn input(input: &Json) -> Self {
        Self::small_or_preview(input, |input| input.value())
    }

    /// `json` whole as `whole` builds it when it is small, else its preview.
    pub(crate) fn small_or_preview(json: &Json, whole: impl FnOnce(&Json) -> Value) -> Self {
        match json.raw().len() <= INLINE {
            true => Self::Inline { value: whole(json) },
            false => Self::preview(json, head(json)),
        }
    }

    /// The events of a result whose content is `output`, a string or a
    /// list of blocks, which `event` makes of its body: then, when it is
    /// small, an other event for each block that holds no text it knows.
    pub(crate) fn output(
        output: Option<&Json>,
        event: impl FnOnce(Self) -> EventKind,
    ) -> Vec<EventKind> {
        let (body, others) = Self::output_parts(output);
        let others = others.into_iter().map(|record| EventKind::Other { record });
        std::iter::once(event(body)).chain(others).collect()
    }

    /// The body of a result whose content is `output`, as [`Self::output`]
    /// makes it, and the blocks that hold no text it knows.
    pub(crate) fn output_parts(output: Option<&Json>) -> (Self, Vec<Value>) {
        match output.filter(|output| output.raw().len() > INLINE) {
            Some(output) => (Self::preview(output, output_head(output)), Vec::new()),
            None => {
                let content = content(output);
                let text = Value::String(content.text);
                (Self::Inline { value: text }, content.unrecognised)
            }
        }
    }

    fn preview(json: &Json, head: String) -> Self {
        Self::Preview {
            head,
            range: json.range(),
        }
    }
}

/// The text of a result's content as [`Body::Preview`]'s range holds it,
/// the fetched bytes of an output's JSON: its text blocks a line apart, or
/// the JSON as written when it holds no text but other data, as Codex's
/// list of the tools a search found does.
pub fn output_text(bytes: &[u8]) -> String {
    let json = String::from_utf8_lossy(bytes);
    let content = content(Json::parse(&json, 0).as_ref());
    match content.text.is_empty() && !content.unrecognised.is_empty() {
        true => json.into_owned(),
        false => content.text,
    }
}

/// The first lines of `json`: a string's text, else its JSON; all of it
/// when it is small.
fn head(json: &Json) -> String {
    let head = match json.is_string() {
        true => string_head(json.raw()),
        false => prefix(json.raw()).to_owned(),
    };
    match json.raw().len() > INLINE {
        true => first_lines(head),
        false => head,
    }
}

/// The first lines of a result's content: of a string, or of its first
/// block with text.
fn output_head(output: &Json) -> String {
    let text = output.items().and_then(|blocks| {
        (blocks.into_iter())
            .map(unwrapped)
            .find_map(|block| block.get("text"))
    });
    head(text.as_ref().unwrap_or(output))
}

/// The text of the start of `raw`, a JSON string, at most [`INLINE`] bytes
/// of it, decoded without reading the rest.
fn string_head(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let (mut index, mut cut) = (1, 1);
    while index < bytes.len() && index <= INLINE {
        if raw.is_char_boundary(index) {
            cut = index;
        }
        index += match bytes[index] {
            b'"' => break,
            b'\\' => escape_length(&bytes[index..]),
            _ => 1,
        };
    }
    serde_json::from_str(&format!("{}\"", &raw[..cut])).unwrap_or_default()
}

/// The length of the escape `escape` starts with: a pair of UTF-16
/// surrogates escaped as one character.
fn escape_length(escape: &[u8]) -> usize {
    let high_surrogate = escape.len() >= 4
        && escape[1] == b'u'
        && escape[2].eq_ignore_ascii_case(&b'd')
        && matches!(escape[3].to_ascii_lowercase(), b'8'..=b'9' | b'a'..=b'b');
    match escape.get(1) {
        Some(b'u') if high_surrogate => 12,
        Some(b'u') => 6,
        _ => 2,
    }
}

/// At most [`INLINE`] bytes of `text`, ending at a character's end.
fn prefix(text: &str) -> &str {
    let mut end = text.len().min(INLINE);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `text` up to its last whole line, when it has one, at most [`INLINE`]
/// bytes of it.
fn first_lines(text: String) -> String {
    let text = prefix(&text);
    match text.rfind('\n') {
        Some(end) if end > 0 => text[..end].to_owned(),
        _ => text.to_owned(),
    }
}

#[cfg(test)]
mod tests;
