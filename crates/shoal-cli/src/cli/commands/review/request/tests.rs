use super::*;

#[test]
fn a_request_prints_the_review_its_commit_and_its_reviewer() {
    let review: Review = serde_json::from_value(serde_json::json!({
        "id": 1, "number": 1, "workspace_id": "work", "workspace": "Fix login",
        "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "reviewer", "name": "Review of Fix login", "number": 2}, "agent": "claude"},
        "state": "pending", "head": "4999822c41aa0123456789abcdef0123456789ab", "created_at": 0,
    }))
    .unwrap();
    let printed = requested(&review);
    assert_eq!(
        printed,
        "review1 of Fix login at 4999822c41aa: reviewing by s2 Review of Fix login. Its \
         findings arrive as a message; shoal watch review1 waits for them."
    );
}
