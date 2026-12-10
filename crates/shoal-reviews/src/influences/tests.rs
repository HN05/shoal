use super::StoredInfluences;

/// Influences' records, which take every part of their shape.
pub(super) fn influences() -> Vec<StoredInfluences> {
    let influences = serde_json::json!([
        {
            "reviewer": "reviewer",
            "influences": [
                {"kind": "message", "by": "work", "at": 1, "review": 3},
                {"kind": "task", "by": "work", "at": 2, "review": 3},
                {"kind": "conversion", "by": "parent", "at": 3},
                {"kind": "permissions", "by": "work", "at": 4},
            ],
        },
    ]);
    serde_json::from_value(influences).unwrap()
}
