use super::{StoredModel, StoredPosted, StoredReview};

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

/// Reviews' records, which take every part of their shape.
pub(super) fn reviews() -> Vec<StoredReview> {
    let reviews = serde_json::json!([
        {"created_at": 1},
        {
            "created_at": 1, "reviewer": "claude", "head": "a1b2c3d", "base": "f0e1d2c",
            "started_at": 2, "ended_at": 3, "summary": "Two findings",
            "session": "session-1",
        },
        {"created_at": 1, "cancelled_by": "work", "ended_at": 3},
        {"created_at": 1, "waits_for_recovery": true},
    ]);
    serde_json::from_value(reviews).unwrap()
}
