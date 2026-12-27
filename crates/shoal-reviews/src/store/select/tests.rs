use proptest::{collection::vec, option, prelude::*};
use shoal_core::test_support::properties::config;
use shoal_protocol::time::UnixTime;

use super::*;
use crate::store::records::{StoredPart, StoredReview};

fn pr(number: u32) -> ReviewTarget {
    ReviewTarget::Pr {
        url: pull(number),
        head: "topic".into(),
        base: "main".into(),
        publish: false,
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
        ..StoredReview::new(
            (ReviewId(1), 1),
            (&"work".into(), crate::store::target::Stored::Workspace),
            (crate::store::OpenerKind::Reviewer, "reviewer".into(), None),
            UnixTime::from_seconds(1),
        )
    }
}

fn agent(name: &str) -> Agent {
    Agent::unchecked(name.into())
}

fn reviewer_row(id: i64, reviewer: &str, by: &str, subject: u32) -> ReviewerRow {
    ReviewerRow {
        id: ReviewId(id),
        selector: crate::reviews::selector(None, 1),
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
fn a_request_wakes_the_newest_reviewer_of_the_agent_it_names() {
    let rows = [
        reviewer_row(4, "codex-reviewer", "codex", 8),
        reviewer_row(3, "new-reviewer", "claude", 0),
        reviewer_row(2, "old-reviewer", "claude", 8),
    ];
    let found = |by: Option<&str>, pull: Option<u32>| {
        let (by, pull) = (by.map(agent), pull.map(super::tests::pull));
        reviewer_of(&rows, by.as_ref(), pull.as_ref()).map(|row| row.reviewer.clone())
    };
    assert_eq!(found(Some("claude"), None), Some("new-reviewer".into()));
    assert_eq!(found(Some("claude"), Some(8)), Some("old-reviewer".into()));
    assert_eq!(found(Some("claude"), Some(9)), None);
    assert_eq!(found(Some("pi"), None), None);
    assert_eq!(found(None, None), Some("codex-reviewer".into()));
}

#[test]
fn a_reviewer_that_switched_is_found_only_by_the_agent_it_switched_to() {
    let rows = [
        reviewer_row(3, "switched", "claude", 0),
        reviewer_row(2, "switched", "codex", 0),
        reviewer_row(1, "steady", "codex", 0),
    ];
    let found = |rows: &[ReviewerRow], by: &str| {
        reviewer_of(rows, Some(&agent(by)), None).map(|row| row.reviewer.clone())
    };
    assert_eq!(found(&rows, "claude"), Some("switched".into()));
    assert_eq!(found(&rows, "codex"), Some("steady".into()));
    assert_eq!(found(&rows[..2], "codex"), None);
}

#[test]
fn a_reviewer_without_a_session_keeps_its_agent_only_once_it_finished_a_review() {
    let pending = ReviewerRow {
        state: ReviewState::Pending,
        ..reviewer_row(3, "reviewer", "codex", 0)
    };
    let other = reviewer_row(2, "other", "claude", 0);
    let earlier = reviewer_row(1, "reviewer", "codex", 0);
    let resumed = |rows: &[ReviewerRow], asked: Option<&str>| {
        resumed_agent(rows, &rows[0], asked.map(agent).as_ref())
    };
    let first = [pending.clone(), other.clone()];
    assert_eq!(resumed(&first, None), None);
    assert_eq!(resumed(&first, Some("pi")), Some(agent("pi")));
    let later = [pending, other, earlier];
    assert_eq!(resumed(&later, None), Some(agent("codex")));
}

#[test]
fn only_the_reviews_of_one_commit_of_a_series_are_in_it() {
    let rows = vec![
        (ReviewId(1), record(None)),
        (ReviewId(2), part_of(2)),
        (ReviewId(3), part_of(2)),
        (ReviewId(4), part_of(4)),
    ];
    assert_eq!(in_series(rows, ReviewId(2)), [ReviewId(2), ReviewId(3)]);
}

fn part_of(lead: i64) -> StoredReview {
    StoredReview {
        part: Some(StoredPart {
            series: "a1b2c3d".into(),
            base: "b0b1b2b".into(),
            lead: ReviewId(lead),
            position: 1,
            count: 2,
            subject: "One".to_owned(),
            patch_id: "9f8e7d".to_owned(),
        }),
        ..record(Some("f0e1d2c"))
    }
}

/// A workspace's review as a generator gives it: its ID and the series it
/// is of, if any.
type Given = (i64, Option<i64>);

fn workspace_reviews() -> impl Strategy<Value = Vec<Given>> {
    vec(option::of(0..3i64), 0..12)
        .prop_map(|leads| (1..).zip(leads).collect::<Vec<_>>())
        .prop_shuffle()
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn the_reviews_of_a_series_are_its_own_in_order(
        reviews in workspace_reviews(),
        lead in 0..3i64,
    ) {
        let expected: Vec<_> = (reviews.iter())
            .filter(|given| given.1 == Some(lead))
            .map(|given| ReviewId(given.0))
            .collect();
        let rows = (reviews.iter())
            .map(|&(id, of)| (ReviewId(id), of.map_or_else(|| record(None), part_of)))
            .collect();
        prop_assert_eq!(in_series(rows, ReviewId(lead)), expected);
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
