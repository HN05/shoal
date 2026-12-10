use super::{StoredPosted, StoredReview};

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
            "created_at": 1, "head": "a1b2c3d", "base": "f0e1d2c", "ended_at": 3,
            "summary": "Two findings",
        },
        {"created_at": 1, "cancelled_by": "work", "ended_at": 3},
        {"created_at": 1, "untold": true},
        {"created_at": 1, "head": "a1b2c3d", "base": "f0e1d2c", "ended_at": 3, "vouched": 2},
        {
            "created_at": 1, "head": "a1b2c3d", "base": "f0e1d2c",
            "part": {
                "series": "c3d4e5f", "base": "b0b1b2b", "lead": 4, "position": 2, "count": 3,
                "subject": "Read the series", "patch_id": "9f8e7d",
            },
        },
    ]);
    serde_json::from_value(reviews).unwrap()
}
