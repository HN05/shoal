use super::{StoredModel, StoredPosted};

/// Models as reviews' rows keep them.
pub(super) fn models() -> Vec<StoredModel> {
    let models = serde_json::json!([
        {"model": "opus", "effort": "high"},
        {"model": "sonnet"},
        {"effort": "low"},
    ]);
    serde_json::from_value(models).unwrap()
}

/// Postings as reviews' rows keep them.
pub(super) fn posted() -> Vec<StoredPosted> {
    let posted = serde_json::json!([
        {"posted": "posted", "url": "https://forge.example/team/repo/pulls/12#review-3"},
        {"posted": "failed", "error": "the forge refused the review"},
    ]);
    serde_json::from_value(posted).unwrap()
}
