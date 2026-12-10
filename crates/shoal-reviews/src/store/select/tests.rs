use proptest::{collection::vec, option, prelude::*};
use shoal_core::test_support::properties::config;
use shoal_protocol::time::UnixTime;

use super::*;
use crate::store::records::StoredReview;

fn pr(number: u32) -> ReviewTarget {
    ReviewTarget::Pr {
        url: pull(number),
        head: "topic".into(),
        base: "main".into(),
        post: false,
    }
}

fn pull(number: u32) -> ItemRef {
    format!("https://forge.example/team/repo/pulls/{number}")
        .parse()
        .unwrap()
}

fn record(head: Option<&str>) -> StoredReview {
    StoredReview {
        head: head.map(|head| head.parse().unwrap()),
        ..StoredReview::new(UnixTime::from_seconds(1))
    }
}

fn agent(name: &str) -> Agent {
    Agent::unchecked(name.into())
}

/// A reviewer's review: its ID, the reviewer's space and agent, and its
/// subject, 0 for the workspace or a PR's number.
fn reviewer_row(id: i64, reviewer: &str, by: &str, subject: u32) -> ReviewerRow {
    ReviewerRow {
        id: ReviewId(id),
        lead: ReviewId(id),
        reviewer: reviewer.into(),
        agent: agent(by),
        target: match subject {
            0 => ReviewTarget::Workspace,
            number => pr(number),
        },
        state: ReviewState::Finished,
        head: None,
        influenced: false,
    }
}

#[test]
fn a_request_wakes_the_newest_reviewer_of_its_agent() {
    let rows = [
        reviewer_row(4, "codex-reviewer", "codex", 8),
        reviewer_row(3, "new-reviewer", "claude", 0),
        reviewer_row(2, "old-reviewer", "claude", 8),
    ];
    let found = |by: &str, pull: Option<u32>| {
        let pull = pull.map(super::tests::pull);
        reviewer_of(&rows, &agent(by), pull.as_ref()).map(|row| row.reviewer.clone())
    };
    // A workspace's reviewers review its work whatever names it.
    assert_eq!(found("claude", None), Some("new-reviewer".into()));
    // A PR reviewed without a workspace has reviewers of its own.
    assert_eq!(found("claude", Some(8)), Some("old-reviewer".into()));
    assert_eq!(found("claude", Some(9)), None);
    assert_eq!(found("pi", None), None);
}

#[test]
fn only_the_reviews_of_a_commit_are_at_it() {
    let head: CommitId = "a1b2c3d".parse().unwrap();
    let rows = vec![
        (ReviewId(1), record(Some("a1b2c3d"))),
        (ReviewId(2), record(Some("f0e1d2c"))),
        (ReviewId(3), record(None)),
        (ReviewId(4), record(Some("a1b2c3d"))),
    ];
    assert_eq!(at_head(rows, &head), [ReviewId(1), ReviewId(4)]);
}

/// A workspace's review as a generator gives it: its ID and the commit it
/// is of, if any.
type Given = (i64, Option<u32>);

/// A workspace's reviews, in any order.
fn workspace_reviews() -> impl Strategy<Value = Vec<Given>> {
    vec(option::of(0..3u32), 0..12)
        .prop_map(|heads| (1..).zip(heads).collect::<Vec<_>>())
        .prop_shuffle()
}

fn commit(head: u32) -> CommitId {
    CommitId::from(format!("commit-{head}"))
}

proptest! {
    #![proptest_config(config())]

    /// The reviews at a commit are those of that commit, in the order the
    /// rows list them.
    #[test]
    fn the_reviews_at_a_commit_are_its_own_in_order(
        reviews in workspace_reviews(),
        head in 0..3u32,
    ) {
        let expected: Vec<_> = (reviews.iter())
            .filter(|given| given.1 == Some(head))
            .map(|given| ReviewId(given.0))
            .collect();
        let rows = (reviews.iter())
            .map(|&(id, of)| {
                let head = of.map(commit);
                (ReviewId(id), record(head.as_ref().map(CommitId::as_str)))
            })
            .collect();
        prop_assert_eq!(at_head(rows, &commit(head)), expected);
    }
}

#[test]
fn the_only_pending_review_of_reviewers_is_cancelled_and_several_are_refused() {
    let state = |id, state| ReviewerRow {
        state,
        ..reviewer_row(id, "reviewer", "claude", 0)
    };
    let finished = state(1, ReviewState::Finished);
    assert_eq!(pending(std::slice::from_ref(&finished)).unwrap(), None);
    let one = [state(2, ReviewState::Pending), finished.clone()];
    assert_eq!(pending(&one).unwrap(), Some(ReviewId(2)));
    let two = [
        state(3, ReviewState::Pending),
        state(2, ReviewState::Pending),
    ];
    assert!(pending(&two).is_err());
    // A series reviewed commit by commit is one request, whose first
    // pending review is cancelled.
    let part = |id| ReviewerRow {
        lead: ReviewId(4),
        ..state(id, ReviewState::Pending)
    };
    let series = [part(6), part(5), state(4, ReviewState::Finished)];
    assert_eq!(pending(&series).unwrap(), Some(ReviewId(5)));
}

#[test]
fn a_pr_s_reviews_are_its_newest_reviewer_s_whatever_its_agent() {
    let rows = [
        reviewer_row(3, "workspace-reviewer", "claude", 0),
        reviewer_row(2, "codex-reviewer", "codex", 8),
        reviewer_row(1, "claude-reviewer", "claude", 8),
    ];
    let found = |number| of_pull(&rows, &pull(number)).map(|row| row.reviewer.to_string());
    assert_eq!(found(8).as_deref(), Some("codex-reviewer"));
    assert_eq!(found(9), None);
}

#[test]
fn a_pr_s_earlier_reviews_are_those_of_each_of_its_reviewers() {
    let rows = [
        reviewer_row(4, "codex-reviewer", "codex", 8),
        reviewer_row(3, "workspace-reviewer", "claude", 0),
        reviewer_row(2, "claude-reviewer", "claude", 8),
        reviewer_row(1, "codex-reviewer", "codex", 8),
    ];
    let spaces = reviewers_of_pull(&rows, &pull(8));
    assert_eq!(
        spaces,
        [
            SpaceId::from("codex-reviewer"),
            SpaceId::from("claude-reviewer")
        ]
    );
}
