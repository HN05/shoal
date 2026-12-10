use super::*;
use crate::reviews::{CommitPart, Influence, InfluenceKind, ReviewId};
use shoal_protocol::threads::ThreadSpace;
use shoal_protocol::time::UnixTime;

/// The commit `name` of a series, which makes the changes `patch_id`.
fn commit(name: &str, patch_id: &str) -> SeriesCommit {
    SeriesCommit {
        commit: name.into(),
        parent: format!("{name}-parent").as_str().into(),
        subject: name.to_owned(),
        patch_id: patch_id.to_owned(),
    }
}

/// Review `id`, in `state`, of a commit that made the changes `patch_id`.
fn review(id: i64, state: &str, patch_id: &str) -> Review {
    let mut review: Review = serde_json::from_value(serde_json::json!({
        "id": id, "workspace_id": "work", "workspace": "fix-login",
        "target": {"kind": "workspace"},
        "author": {"by": "reviewer", "space": {"id": "reviewer"}, "agent": "claude"},
        "state": state, "created_at": 0, "head": "old", "base": "old-parent",
    }))
    .unwrap();
    review.part = Some(CommitPart {
        series: "old-head".into(),
        base: "b0b1b2b".into(),
        lead: ReviewId(1),
        position: 1,
        count: 1,
        subject: "Old".to_owned(),
        patch_id: patch_id.to_owned(),
    });
    review
}

fn names(commits: &[SeriesCommit]) -> Vec<&str> {
    commits
        .iter()
        .map(|commit| commit.commit.as_str())
        .collect()
}

#[test]
fn only_the_commits_whose_changes_no_review_saw_go_to_the_reviewer() {
    let series = vec![commit("a", "1"), commit("b", "2"), commit("c", "3")];
    let earlier = [review(1, "finished", "1"), review(2, "finished", "3")];
    assert_eq!(names(&to_review(series, &earlier)), ["b"]);
}

#[test]
fn a_cancelled_or_influenced_review_leaves_its_commit_to_review() {
    let series = vec![commit("a", "1"), commit("b", "2")];
    let mut influenced = review(2, "finished", "2");
    influenced.influences.push(Influence {
        kind: InfluenceKind::Message,
        by: ThreadSpace::here("work".into()),
        at: UnixTime::from_seconds(1),
        vouched: false,
    });
    let earlier = [review(1, "cancelled", "1"), influenced];
    assert_eq!(names(&to_review(series, &earlier)), ["a", "b"]);
}

#[test]
fn a_series_whose_every_commit_was_reviewed_goes_to_the_reviewer_again() {
    let series = vec![commit("a", "1"), commit("b", "2")];
    let earlier = [review(1, "finished", "1"), review(2, "finished", "2")];
    assert_eq!(names(&to_review(series, &earlier)), ["a", "b"]);
}
