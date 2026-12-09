use super::*;

/// Readings as their records keep them.
pub(super) fn readings() -> Vec<Reading> {
    let readings = serde_json::json!([{"reader_id": "chat", "read_id": "work"}]);
    serde_json::from_value(readings).unwrap()
}
