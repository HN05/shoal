use super::*;

/// The spaces moves take as their records keep them.
pub(super) fn taken() -> Vec<Taken> {
    let taken = serde_json::json!([
        {"space_id": "space-0", "operation_id": 1},
        {"space_id": "space-1", "operation_id": 1},
    ]);
    serde_json::from_value(taken).unwrap()
}
