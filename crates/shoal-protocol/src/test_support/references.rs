use serde_json::json;

use crate::references::Mention;

/// References that name an entity of every kind, take each optional field
/// both present and absent, and include an empty set.
pub fn mentions() -> Vec<Mention> {
    let mentions = json!([
        {"written": "s3", "selector": "s3", "total": 1,
            "entities": [{"selector": "s3", "kind": "space", "name": "parser",
                "state": "working"}]},
        {"written": "s3/t", "selector": "s3/t", "total": 9,
            "entities": [
                {"selector": "s3/t2", "numbers": ["s3/t2", "s5/t1"], "kind": "thread",
                    "name": "Postgres?", "state": "open"},
                {"selector": "r1/pr4", "kind": "pr", "name": "Fix login", "state": "draft",
                    "url": "https://forge.example/owner/repo/pulls/4"},
                {"selector": "r1/i42", "kind": "issue", "url":
                    "https://forge.example/owner/repo/issues/42"},
                {"selector": "r1/ci2765", "kind": "ci", "state": "failed"},
                {"selector": "m1", "kind": "machine", "name": "desk", "state": "online"},
                {"selector": "r1", "kind": "repository", "name": "repo"},
                {"selector": "a7", "kind": "alert", "state": "unread"},
                {"selector": "s3/ap4", "kind": "approval", "state": "pending"},
                {"selector": "s3/t2/post1", "kind": "post", "name": "Use Postgres"},
                {"selector": "s3/review2", "kind": "review"},
                {"selector": "s4", "kind": "space"}]},
        {"written": "s9/s", "selector": "s9/s", "total": 0},
    ]);
    serde_json::from_value(mentions).expect("the sample references read as mentions")
}
