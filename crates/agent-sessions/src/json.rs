//! Reading records whose shape may change, from the bytes of their line. A
//! field is read only when asked for, so a large body is never built into a
//! tree, and a missing or differently typed field reads as absent rather
//! than failing the record.
use std::{cell::OnceCell, collections::HashMap, ops::Range};

use serde_json::{Value, value::RawValue};

use crate::EventKind;

#[derive(Debug, Clone)]
pub struct Json<'a> {
    raw: &'a RawValue,
    at: u64,
    fields: OnceCell<HashMap<String, &'a RawValue>>,
}

impl<'a> Json<'a> {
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

    fn within(&self, raw: &'a RawValue) -> Self {
        Self::new(raw, self.at + distance(self.raw.get(), raw.get()))
    }

    pub(crate) fn get(&self, key: &str) -> Option<Self> {
        let fields = self.fields.get_or_init(|| match self.starts_with(b'{') {
            true => serde_json::from_str(self.raw.get()).unwrap_or_default(),
            false => HashMap::new(),
        });
        fields.get(key).map(|raw| self.within(raw))
    }

    pub(crate) fn items(&self) -> Option<Vec<Self>> {
        if !self.starts_with(b'[') {
            return None;
        }
        let items: Vec<&RawValue> = serde_json::from_str(self.raw.get()).ok()?;
        Some(items.into_iter().map(|raw| self.within(raw)).collect())
    }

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

    pub(crate) fn value(&self) -> Value {
        serde_json::from_str(self.raw.get()).unwrap_or(Value::Null)
    }

    pub(crate) fn raw(&self) -> &'a str {
        self.raw.get()
    }

    pub(crate) fn range(&self) -> Range<u64> {
        self.at..self.at + self.raw.get().len() as u64
    }

    pub(crate) fn string(&self, key: &str) -> Option<String> {
        self.get(key)?.as_string()
    }

    pub(crate) fn is(&self, key: &str, expected: &str) -> bool {
        self.string(key).as_deref() == Some(expected)
    }

    pub(crate) fn count(&self, key: &str) -> u64 {
        let count = self.get(key).and_then(|count| count.raw().parse().ok());
        count.unwrap_or(0)
    }

    pub(crate) fn flag(&self, key: &str) -> bool {
        self.get(key).is_some_and(|flag| flag.raw() == "true")
    }

    fn starts_with(&self, byte: u8) -> bool {
        self.raw.get().as_bytes().first() == Some(&byte)
    }
}

fn distance(outer: &str, inner: &str) -> u64 {
    (inner.as_ptr() as usize).saturating_sub(outer.as_ptr() as usize) as u64
}

const UNTOLD_BLOCKS: &[&str] = &["document", "image", "input_image", "tool_reference"];

#[derive(Debug, Default)]
pub(crate) struct Content {
    pub(crate) text: String,
    pub(crate) unrecognised: Vec<Value>,
}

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

pub(crate) fn unwrapped(block: Json) -> Json {
    match block.get("content").filter(|_| block.is("type", "content")) {
        Some(wrapped) => wrapped,
        None => block,
    }
}

pub(crate) fn is_untold(block: &Json) -> bool {
    block
        .string("type")
        .is_some_and(|kind| UNTOLD_BLOCKS.contains(&kind.as_str()))
}

impl Content {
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
