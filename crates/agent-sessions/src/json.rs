//! Reading records whose shape may change, from the bytes of their line. A
//! field is read only when asked for, so a large body is never built into a
//! tree, and a missing or differently typed field reads as absent rather
//! than failing the record.
use std::{cell::OnceCell, collections::HashMap, ops::Range};

use serde_json::{Value, value::RawValue};

use crate::EventKind;

/// A JSON value of a record, as its file holds it.
#[derive(Debug, Clone)]
pub struct Json<'a> {
    raw: &'a RawValue,
    /// Where `raw` starts in its file.
    at: u64,
    fields: OnceCell<HashMap<String, &'a RawValue>>,
}

impl<'a> Json<'a> {
    /// The value `text` holds, which starts at `at` in its file; none when
    /// it holds no JSON.
    pub(crate) fn parse(text: &'a str, at: u64) -> Option<Self> {
        let raw: &RawValue = serde_json::from_str(text).ok()?;
        Some(Self::new(raw, at + distance(text, raw.get())))
    }

    fn new(raw: &'a RawValue, at: u64) -> Self {
        Self {
            raw,
            at,
            fields: OnceCell::new(),
        }
    }

    /// `raw`, a value within this one.
    fn within(&self, raw: &'a RawValue) -> Self {
        Self::new(raw, self.at + distance(self.raw.get(), raw.get()))
    }

    /// The field `key` of an object.
    pub(crate) fn get(&self, key: &str) -> Option<Self> {
        let fields = self.fields.get_or_init(|| match self.starts_with(b'{') {
            true => serde_json::from_str(self.raw.get()).unwrap_or_default(),
            false => HashMap::new(),
        });
        fields.get(key).map(|raw| self.within(raw))
    }

    /// The items of an array.
    pub(crate) fn items(&self) -> Option<Vec<Self>> {
        if !self.starts_with(b'[') {
            return None;
        }
        let items: Vec<&RawValue> = serde_json::from_str(self.raw.get()).ok()?;
        Some(items.into_iter().map(|raw| self.within(raw)).collect())
    }

    /// A string's text.
    pub(crate) fn as_string(&self) -> Option<String> {
        match self.starts_with(b'"') {
            true => serde_json::from_str(self.raw.get()).ok(),
            false => None,
        }
    }

    pub(crate) fn is_object(&self) -> bool {
        self.starts_with(b'{')
    }

    pub(crate) fn is_string(&self) -> bool {
        self.starts_with(b'"')
    }

    pub(crate) fn is_null(&self) -> bool {
        self.raw.get() == "null"
    }

    /// The value built whole.
    pub(crate) fn value(&self) -> Value {
        serde_json::from_str(self.raw.get()).unwrap_or(Value::Null)
    }

    /// The JSON as its file holds it.
    pub(crate) fn raw(&self) -> &'a str {
        self.raw.get()
    }

    /// Where its JSON lies in its file.
    pub(crate) fn range(&self) -> Range<u64> {
        self.at..self.at + self.raw.get().len() as u64
    }

    /// The string at `key`.
    pub(crate) fn string(&self, key: &str) -> Option<String> {
        self.get(key)?.as_string()
    }

    /// Whether the string at `key` is `expected`.
    pub(crate) fn is(&self, key: &str, expected: &str) -> bool {
        self.string(key).as_deref() == Some(expected)
    }

    /// The count at `key`, 0 when it has none.
    pub(crate) fn count(&self, key: &str) -> u64 {
        let count = self.get(key).and_then(|count| count.raw().parse().ok());
        count.unwrap_or(0)
    }

    /// Whether the flag `key` is set.
    pub(crate) fn flag(&self, key: &str) -> bool {
        self.get(key).is_some_and(|flag| flag.raw() == "true")
    }

    fn starts_with(&self, byte: u8) -> bool {
        self.raw.get().as_bytes().first() == Some(&byte)
    }
}

/// How far `inner`, a slice of `outer`, starts past it.
fn distance(outer: &str, inner: &str) -> u64 {
    (inner.as_ptr() as usize).saturating_sub(outer.as_ptr() as usize) as u64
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
pub(crate) fn content(content: Option<&Json>) -> Content {
    let Some(content) = content.filter(|content| !content.is_null()) else {
        return Content::default();
    };
    if let Some(text) = content.as_string() {
        return Content {
            text,
            unrecognised: Vec::new(),
        };
    }
    let Some(blocks) = content.items() else {
        return Content {
            text: String::new(),
            unrecognised: vec![content.value()],
        };
    };
    let mut texts = Vec::new();
    let mut unrecognised = Vec::new();
    for block in blocks.into_iter().map(unwrapped) {
        match block.string("text") {
            Some(text) => texts.push(text),
            None if is_untold(&block) => {}
            None => unrecognised.push(block.value()),
        }
    }
    Content {
        text: texts.join("\n"),
        unrecognised,
    }
}

/// The block that `block` wraps where it is an item of an ACP tool call's
/// content, `{"type": "content", "content": <block>}`; else `block`.
pub(crate) fn unwrapped(block: Json) -> Json {
    match block.get("content").filter(|_| block.is("type", "content")) {
        Some(wrapped) => wrapped,
        None => block,
    }
}

/// Whether `block` holds something events leave out.
pub(crate) fn is_untold(block: &Json) -> bool {
    block
        .string("type")
        .is_some_and(|kind| UNTOLD_BLOCKS.contains(&kind.as_str()))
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
