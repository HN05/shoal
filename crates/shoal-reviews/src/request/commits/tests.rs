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
        "id": id, "number": 1, "workspace_id": "work", "workspace": "fix-login",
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
    assert_eq!(names(&to_review(series, (&earlier, &"work".into()))), ["b"]);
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
    assert_eq!(
        names(&to_review(series, (&earlier, &"work".into()))),
        ["a", "b"]
    );
}

#[test]
fn a_series_whose_every_commit_was_reviewed_goes_to_the_reviewer_again() {
    let series = vec![commit("a", "1"), commit("b", "2")];
    let earlier = [review(1, "finished", "1"), review(2, "finished", "2")];
    assert_eq!(
        names(&to_review(series, (&earlier, &"work".into()))),
        ["a", "b"]
    );
}

#[test]
fn only_the_reviews_the_gates_read_spare_a_commit() {
    // A PR reviewed without a workspace keeps each reviewer's reviews in
    // the reviewer's own, and its gates read the newest reviewer's alone.
    let series = vec![commit("a", "1"), commit("b", "2")];
    let mut elsewhere = review(2, "finished", "2");
    elsewhere.workspace_id = "old-reviewer".into();
    let earlier = [review(1, "finished", "1"), elsewhere];
    assert_eq!(names(&to_review(series, (&earlier, &"work".into()))), ["b"]);
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// A request sends, in the series' order, each commit whose changes no
    /// finished review of the workspace its gates read saw uninfluenced, or
    /// every commit when each has one; reviews of other workspaces never
    /// spare a commit.
    #[test]
    fn a_request_sends_the_commits_the_gates_would_not_count(
        patches in proptest::collection::vec(0..4u8, 1..6),
        given in proptest::collection::vec(
            (0..4u8, 0..3u8, proptest::bool::ANY, proptest::bool::ANY),
            0..8,
        ),
    ) {
        let series: Vec<SeriesCommit> = (patches.iter().enumerate())
            .map(|(at, patch)| commit(&format!("c{at}"), &patch.to_string()))
            .collect();
        let earlier: Vec<Review> = (1..).zip(&given)
            .map(|(id, &(patch, state, elsewhere, steered))| {
                let state = ["finished", "pending", "cancelled"][usize::from(state)];
                let mut review = review(id, state, &patch.to_string());
                if elsewhere {
                    review.workspace_id = "old-reviewer".into();
                }
                if steered {
                    review.influences.push(Influence {
                        kind: InfluenceKind::Message,
                        by: ThreadSpace::here("work".into()),
                        at: UnixTime::from_seconds(1),
                        vouched: false,
                    });
                }
                review
            })
            .collect();
        let spares = |patch: &u8| {
            given.iter().any(|&(saw, state, elsewhere, steered)| {
                saw == *patch && state == 0 && !elsewhere && !steered
            })
        };
        let unspared: Vec<String> = (patches.iter().enumerate())
            .filter(|(_, patch)| !spares(patch))
            .map(|(at, _)| format!("c{at}"))
            .collect();
        let expected = match unspared.is_empty() {
            true => (0..patches.len()).map(|at| format!("c{at}")).collect(),
            false => unspared,
        };
        let sent = to_review(series, (&earlier, &"work".into()));
        proptest::prop_assert_eq!(names(&sent), expected);
    }
}
