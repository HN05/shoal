use super::*;
use crate::reviews::CommitPart;

/// A review of the commit `commit`, of one commit of the series that ends
/// at `series` when there is one.
fn review(commit: &str, series: Option<&str>) -> Review {
    let mut review: Review = serde_json::from_value(serde_json::json!({
        "id": 4, "number": 1, "workspace_id": "work", "workspace": "fix-login",
        "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "reviewer"}, "agent": "claude"},
        "state": "finished", "created_at": 0, "head": commit,
    }))
    .unwrap();
    review.part = series.map(|series| CommitPart {
        series: series.into(),
        base: "b0".into(),
        lead: ReviewId(4),
        position: 1,
        count: 2,
        subject: "One".to_owned(),
        patch_id: "p1".to_owned(),
    });
    review
}

#[test]
fn a_review_is_outdated_once_head_moves_past_what_its_request_asked_for() {
    let head = CommitId::from("b");
    assert!(!is_outdated(&review("b", None), &head));
    assert!(is_outdated(&review("a", None), &head));
    // A series' earlier commit stays current while HEAD is its last.
    assert!(!is_outdated(&review("a", Some("b")), &head));
    assert!(is_outdated(&review("a", Some("a")), &head));
}
