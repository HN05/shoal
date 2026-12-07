use super::Queued;

/// Queued items as their records keep them.
pub(super) fn queued() -> Vec<Queued> {
    let queued = serde_json::json!([
        {"item": "https://forge.example/o/r/issues/1", "pending": true},
        {"item": "https://forge.example/o/r/issues/2"},
    ]);
    serde_json::from_value(queued).unwrap()
}
