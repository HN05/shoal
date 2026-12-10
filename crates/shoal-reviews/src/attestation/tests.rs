use super::*;
use crate::reviews::{Influence, InfluenceKind, ReviewId, ReviewTarget, Severity, Verdict};
use crate::stand_in::finding;
use crate::time::UnixTime;
use shoal_protocol::threads::{Outcome, Resolution, Sender, ThreadSpace};

/// Review `id` of `author`, in `state`, with `findings` findings, of which
/// the first `resolved` are resolved.
fn review(id: i64, author: Author, state: ReviewState, (findings, resolved): (u32, u32)) -> Review {
    Review {
        id: ReviewId(id),
        workspace_id: "work".into(),
        workspace: "fix-login".into(),
        target: ReviewTarget::Workspace,
        author,
        state,
        head: Some("a1b2c3d".into()),
        base: None,
        created_at: UnixTime::from_seconds(1),
        ended_at: None,
        summary: None,
        verdict: None,
        threads: (1..=findings)
            .map(|item| {
                let mut thread = finding(item, "src/a.rs", Severity::Blocker, "It panics.");
                thread.resolution = (item <= resolved).then(fixed);
                thread
            })
            .collect(),
        reopened: Vec::new(),
        posted: None,
        influences: Vec::new(),
        outdated: None,
        part: None,
    }
}

fn fixed() -> Resolution {
    Resolution {
        outcome: Outcome::Fixed,
        by: Sender::Space,
        by_space: Some("work".into()),
        resolved_at: UnixTime::from_seconds(2),
    }
}

fn reviewer() -> Author {
    Author::Reviewer {
        space: ThreadSpace::here("reviewer".into()),
        agent: "claude".into(),
    }
}

/// `review` as one whose reviewer the reviewed agent messaged.
fn influenced(mut review: Review) -> Review {
    review.influences.push(Influence {
        kind: InfluenceKind::Message,
        by: ThreadSpace::here("work".into()),
        at: UnixTime::from_seconds(1),
        vouched: false,
    });
    review
}

fn id(attestation: Attestation<'_>) -> (&'static str, Option<i64>) {
    match attestation {
        Attestation::Failure(review) => ("failure", Some(review.id.0)),
        Attestation::Pending(review) => ("pending", Some(review.id.0)),
        Attestation::Success(review) => ("success", Some(review.id.0)),
        Attestation::Unattested { influenced } => ("unattested", influenced.map(|r| r.id.0)),
    }
}

#[test]
fn a_finished_review_with_every_finding_resolved_attests_its_commit() {
    let reviews = [review(1, reviewer(), ReviewState::Finished, (2, 2))];
    assert_eq!(id(attest(&reviews)), ("success", Some(1)));
}

#[test]
fn a_review_with_unresolved_findings_fails_whatever_else_covers_the_commit() {
    let reviews = [
        review(1, reviewer(), ReviewState::Finished, (2, 1)),
        review(2, reviewer(), ReviewState::Pending, (0, 0)),
        review(3, reviewer(), ReviewState::Finished, (0, 0)),
    ];
    assert_eq!(id(attest(&reviews)), ("failure", Some(1)));
}

#[test]
fn a_reviewer_still_writing_leaves_the_commit_pending() {
    let reviews = [
        review(1, reviewer(), ReviewState::Finished, (0, 0)),
        review(2, reviewer(), ReviewState::Pending, (0, 0)),
    ];
    assert_eq!(id(attest(&reviews)), ("pending", Some(2)));
}

#[test]
fn an_influenced_review_attests_nothing_and_an_uninfluenced_one_still_does() {
    let steered = [influenced(review(
        1,
        reviewer(),
        ReviewState::Finished,
        (0, 0),
    ))];
    assert_eq!(id(attest(&steered)), ("unattested", Some(1)));
    let both = [
        steered[0].clone(),
        review(2, reviewer(), ReviewState::Finished, (1, 1)),
    ];
    assert_eq!(id(attest(&both)), ("success", Some(2)));
}

#[test]
fn a_review_the_user_vouched_for_attests_again() {
    let mut vouched = influenced(review(1, reviewer(), ReviewState::Finished, (0, 0)));
    vouched.influences[0].vouched = true;
    assert_eq!(id(attest(&[vouched])), ("success", Some(1)));
}

#[test]
fn an_influenced_review_with_unresolved_findings_still_fails() {
    let reviews = [influenced(review(
        1,
        reviewer(),
        ReviewState::Finished,
        (1, 0),
    ))];
    assert_eq!(id(attest(&reviews)), ("failure", Some(1)));
}

#[test]
fn reviews_that_judge_nothing_or_ended_cancelled_attest_nothing() {
    assert_eq!(id(attest(&[])), ("unattested", None));
    let summary_only = review(1, Author::User, ReviewState::Finished, (0, 0));
    let cancelled = review(2, reviewer(), ReviewState::Cancelled, (0, 0));
    assert_eq!(
        id(attest(&[summary_only.clone(), cancelled])),
        ("unattested", None)
    );
    let approving = Review {
        verdict: Some(Verdict::Approve),
        ..summary_only
    };
    assert_eq!(id(attest(&[approving])), ("success", Some(1)));
}

#[test]
fn only_an_uninfluenced_covering_review_of_another_commit_may_carry_over() {
    let head = "e4f5a6b".into();
    let covering = Review {
        base: Some("f0e1d2c".into()),
        ..review(1, reviewer(), ReviewState::Finished, (1, 1))
    };
    assert!(may_carry_over(&covering, &head));
    assert!(
        !may_carry_over(&covering, &"a1b2c3d".into()),
        "its own commit"
    );
    assert!(!may_carry_over(&influenced(covering.clone()), &head));
    let unresolved = Review {
        base: Some("f0e1d2c".into()),
        ..review(2, reviewer(), ReviewState::Finished, (1, 0))
    };
    assert!(!may_carry_over(&unresolved, &head));
    let without_base = review(3, reviewer(), ReviewState::Finished, (0, 0));
    assert!(!may_carry_over(&without_base, &head));
}

/// The commit `name` of a series, after `parent`, making the changes
/// `patch_id`.
fn series_commit(name: &str, parent: &str, patch_id: &str) -> SeriesCommit {
    SeriesCommit {
        commit: name.into(),
        parent: parent.into(),
        subject: name.to_owned(),
        patch_id: patch_id.to_owned(),
    }
}

/// Review `id` by the reviewer of the commit `commit` after `parent` on
/// its own, making the changes `patch_id`, in `state` with `findings`.
fn of_one(
    id: i64,
    (commit, parent, patch_id): (&str, &str, &str),
    state: ReviewState,
    findings: (u32, u32),
) -> Review {
    Review {
        head: Some(commit.into()),
        base: Some(parent.into()),
        part: Some(CommitPart {
            series: "s1".into(),
            base: "b0b1b2b".into(),
            lead: ReviewId(1),
            position: 1,
            count: 2,
            subject: commit.to_owned(),
            patch_id: patch_id.to_owned(),
        }),
        ..review(id, reviewer(), state, findings)
    }
}

/// The commit of `series` its `reviews` leave unattested, and how.
fn first_unattested(
    series: &[SeriesCommit],
    whole: &[&Review],
    reviews: &[Review],
) -> Option<(String, (&'static str, Option<i64>))> {
    let found = attest_series(series, whole, reviews)?;
    Some((found.commit.commit.to_string(), id(found.attestation)))
}

#[test]
fn a_series_is_attested_once_every_commit_is() {
    let series = [
        series_commit("c1", "b", "p1"),
        series_commit("c2", "c1", "p2"),
    ];
    let first = of_one(1, ("c1", "b", "p1"), ReviewState::Finished, (0, 0));
    let second = of_one(2, ("c2", "c1", "p2"), ReviewState::Pending, (0, 0));
    let reviews = [first.clone(), second];
    assert_eq!(
        first_unattested(&series, &[], &reviews),
        Some(("c2".to_owned(), ("pending", Some(2))))
    );
    let done = of_one(2, ("c2", "c1", "p2"), ReviewState::Finished, (0, 0));
    assert_eq!(first_unattested(&series, &[], &[first, done]), None);
}

#[test]
fn a_commit_s_review_carries_over_to_a_commit_with_its_changes_and_no_other() {
    let reviews = [
        of_one(1, ("c1", "b", "p1"), ReviewState::Finished, (0, 0)),
        of_one(2, ("c2", "c1", "p2"), ReviewState::Finished, (0, 0)),
    ];
    // A rebase keeps every commit's changes; a new first commit keeps the
    // second's.
    let rebased = [
        series_commit("r1", "m", "p1"),
        series_commit("r2", "r1", "p2"),
    ];
    assert_eq!(first_unattested(&rebased, &[], &reviews), None);
    let changed = [
        series_commit("n1", "m", "p3"),
        series_commit("n2", "n1", "p2"),
    ];
    assert_eq!(
        first_unattested(&changed, &[], &reviews),
        Some(("n1".to_owned(), ("unattested", None)))
    );
    // An influenced review attests no other commit.
    let steered = [influenced(reviews[0].clone()), reviews[1].clone()];
    assert_eq!(
        first_unattested(&rebased, &[], &steered),
        Some(("r1".to_owned(), ("unattested", None)))
    );
}

#[test]
fn a_review_of_the_whole_change_counts_for_each_commit_and_its_findings_fail_them() {
    let series = [
        series_commit("c1", "b", "p1"),
        series_commit("a1b2c3d", "c1", "p2"),
    ];
    let whole = review(3, reviewer(), ReviewState::Finished, (0, 0));
    assert_eq!(first_unattested(&series, &[&whole], &[]), None);
    let open = review(4, reviewer(), ReviewState::Finished, (1, 0));
    assert_eq!(
        first_unattested(&series, &[&whole, &open], &[]),
        Some(("c1".to_owned(), ("failure", Some(4))))
    );
    // A review of the last commit on its own covers only that commit.
    let last = of_one(5, ("a1b2c3d", "c1", "p2"), ReviewState::Finished, (0, 0));
    assert_eq!(
        first_unattested(&series, &[], &[last]),
        Some(("c1".to_owned(), ("unattested", None)))
    );
}

/// An earlier review of one commit as a generator gives it: the changes it
/// saw, 0 to 3, and how it ended.
#[derive(Debug, Clone, Copy)]
enum Earlier {
    Clean,
    Open,
    Influenced,
    Pending,
    Cancelled,
}

fn earlier_reviews() -> impl proptest::strategy::Strategy<Value = Vec<(u8, Earlier)>> {
    use proptest::prelude::*;
    let ended = prop_oneof![
        Just(Earlier::Clean),
        Just(Earlier::Open),
        Just(Earlier::Influenced),
        Just(Earlier::Pending),
        Just(Earlier::Cancelled),
    ];
    proptest::collection::vec((0..4u8, ended), 0..8)
}

/// The review `id` of an earlier commit `old-<id>` that made the changes
/// `patch`, ending as `ended`.
fn earlier(id: i64, (patch, ended): (u8, Earlier)) -> Review {
    let (state, findings) = match ended {
        Earlier::Clean | Earlier::Influenced => (ReviewState::Finished, (1, 1)),
        Earlier::Open => (ReviewState::Finished, (1, 0)),
        Earlier::Pending => (ReviewState::Pending, (0, 0)),
        Earlier::Cancelled => (ReviewState::Cancelled, (0, 0)),
    };
    let commit = format!("old-{id}");
    let review = of_one(
        id,
        (&commit, "old-base", &patch.to_string()),
        state,
        findings,
    );
    match ended {
        Earlier::Influenced => influenced(review),
        _ => review,
    }
}

proptest::proptest! {
    #![proptest_config(shoal_core::test_support::properties::config())]

    /// A series of new commits, as after a rebase, is attested by earlier
    /// reviews exactly where each commit's changes have a finished, resolved
    /// review nobody but the user influenced; the first commit without one
    /// is the one named, and nothing else of those reviews decides it.
    #[test]
    fn earlier_reviews_attest_exactly_the_commits_whose_changes_they_saw(
        patches in proptest::collection::vec(0..4u8, 1..6),
        given in earlier_reviews(),
    ) {
        let series: Vec<SeriesCommit> = (patches.iter().enumerate())
            .map(|(at, patch)| {
                let parent = if at == 0 { "base".to_owned() } else { format!("new-{}", at - 1) };
                series_commit(&format!("new-{at}"), &parent, &patch.to_string())
            })
            .collect();
        let reviews: Vec<Review> = (1..).zip(given.iter().copied())
            .map(|(id, review)| earlier(id, review))
            .collect();
        let carried = |patch: &u8| {
            given.iter().any(|(saw, ended)| saw == patch && matches!(ended, Earlier::Clean))
        };
        let expected = patches.iter().position(|patch| !carried(patch));
        let found = attest_series(&series, &[], &reviews);
        proptest::prop_assert_eq!(
            found.map(|found| (found.commit.commit.to_string(), id(found.attestation))),
            expected.map(|at| (format!("new-{at}"), ("unattested", None)))
        );
    }
}
