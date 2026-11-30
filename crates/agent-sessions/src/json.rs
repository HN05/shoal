//! Reading fields of records whose shape may change: a missing or
//! differently typed field reads as absent rather than failing the record.
use serde_json::Value;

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

/// The text of `content`: the string itself, or the texts of a list of
/// blocks, a line apart. Blocks without text, such as images, add none.
pub(crate) fn text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| string(block, "text"))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}
