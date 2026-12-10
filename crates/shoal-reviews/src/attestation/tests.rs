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
