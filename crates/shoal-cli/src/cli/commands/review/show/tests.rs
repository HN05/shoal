use super::*;

/// A finished review whose reviewer a message steered, vouched for when
/// `vouched`.
fn influenced(vouched: bool) -> Review {
    serde_json::from_value(serde_json::json!({
        "id": 4, "workspace_id": "w1", "workspace": "cache", "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "r1"}, "agent": "claude"},
        "state": "finished", "created_at": 0,
        "influences": [{"kind": "message", "by": {"id": "w1"}, "at": 1, "vouched": vouched}],
    }))
    .unwrap()
}

#[test]
fn an_unvouched_influence_says_the_review_attests_nothing() {
    let line = influence_line(&influenced(false)).unwrap();
    assert!(line.ends_with("attests nothing"), "{line}");
    let vouched = influence_line(&influenced(true)).unwrap();
    assert!(!vouched.contains("attests nothing"), "{vouched}");
    let clean = Review {
        influences: Vec::new(),
        ..influenced(false)
    };
    assert_eq!(influence_line(&clean), None);
}
