use serde_json::{Value, json};

use super::StoredAnswer;

/// Surfaces as posts' rows keep them.
pub(super) fn surfaces() -> Vec<Value> {
    vec![json!({
        "version": "v1.0",
        "createSurface": {
            "surfaceId": "choice",
            "catalogId": "https://a2ui.org/specification/v1_0/basic_catalog.json",
            "components": [{"id": "root", "component": "Text", "text": "Which database?"}],
        },
    })]
}

/// Answers as posts' rows keep them, which take every part of their shape.
pub(super) fn answers() -> Vec<StoredAnswer> {
    let answers = json!([
        {"post": 4, "action": "pick", "values": {"database": "sqlite"}},
        {"action": "choice-1"},
    ]);
    serde_json::from_value(answers).unwrap()
}
