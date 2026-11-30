//! Reading fields of records whose shape may change: a missing or
//! differently typed field reads as absent rather than failing the record.
use serde_json::Value;

use crate::EventKind;

/// The string at `key` of `value`.
pub(crate) fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// The string at `key` of `value`, owned.
pub(crate) fn owned(value: &Value, key: &str) -> Option<String> {
    string(value, key).map(str::to_owned)
}

/// The count at `key` of `value`, 0 when it has none.
pub(crate) fn count(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// Blocks that hold no text, which events leave out, such as images.
const UNTOLD_BLOCKS: &[&str] = &["document", "image", "input_image", "tool_reference"];

/// What a message's or a result's content holds: its text, and the blocks
/// it does not recognise.
#[derive(Debug, Default)]
pub(crate) struct Content {
    pub(crate) text: String,
    pub(crate) unrecognised: Vec<Value>,
}

/// The content `content`: a string, or a list of blocks whose texts it
/// joins a line apart.
pub(crate) fn content(content: Option<&Value>) -> Content {
    match content {
        None | Some(Value::Null) => Content::default(),
        Some(Value::String(text)) => Content {
            text: text.clone(),
            unrecognised: Vec::new(),
        },
        Some(Value::Array(blocks)) => {
            let mut texts = Vec::new();
            let mut unrecognised = Vec::new();
            for block in blocks {
                match string(block, "text") {
                    Some(text) => texts.push(text),
                    None if is_untold(block) => {}
                    None => unrecognised.push(block.clone()),
                }
            }
            Content {
                text: texts.join("\n"),
                unrecognised,
            }
        }
        Some(other) => Content {
            text: String::new(),
            unrecognised: vec![other.clone()],
        },
    }
}

/// Whether `block` holds something events leave out.
pub(crate) fn is_untold(block: &Value) -> bool {
    string(block, "type").is_some_and(|kind| UNTOLD_BLOCKS.contains(&kind))
}

impl Content {
    /// The event its text makes, then each block it does not recognise as
    /// an other event.
    pub(crate) fn told(self, event: impl FnOnce(String) -> EventKind) -> Vec<EventKind> {
        let others = self
            .unrecognised
            .into_iter()
            .map(|record| EventKind::Other { record });
        std::iter::once(event(self.text)).chain(others).collect()
    }
}

#[cfg(test)]
mod tests;
