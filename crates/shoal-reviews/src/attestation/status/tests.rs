use std::collections::BTreeSet;

use proptest::{collection::vec, prelude::*};
use shoal_core::test_support::properties::config;

use shoal_ids::space_ids::SpaceNumber;

use super::*;
use crate::attestation::fixtures::{influenced, review, reviewer};
use crate::reviews::{Publication, ReviewState};

fn whole(reviews: &[Review], commits: u64) -> Vec<Part<'_>> {
    vec![Part {
        reviews: reviews.iter().collect(),
        commits,
    }]
}

fn by_commit(reviews: &[Vec<Review>]) -> Vec<Part<'_>> {
    (reviews.iter())
        .map(|reviews| Part {
            reviews: reviews.iter().collect(),
            commits: 1,
        })
        .collect()
}

fn numbered(review: Review) -> Review {
    Review {
        number: 7,
        workspace_number: Some(SpaceNumber::new(4)),
        ..review
    }
}

fn shown(parts: &[Part<'_>]) -> Option<(StatusState, String)> {
    let status = head_review(parts)?.status();
    Some((status.state, status.description))
}

#[test]
fn a_head_nobody_asked_a_reviewer_to_review_gets_no_status() {
    assert_eq!(shown(&whole(&[], 3)), None);
    let summary_only = [review(1, Author::User, ReviewState::Finished, (0, 0))];
    assert_eq!(shown(&whole(&summary_only, 3)), None);
    assert_eq!(shown(&by_commit(&[vec![], vec![]])), None);
}

#[test]
fn a_running_review_leaves_the_series_unread_until_one_finishes() {
    let running = review(1, reviewer(), ReviewState::Pending, (0, 0));
    assert_eq!(
        shown(&whole(std::slice::from_ref(&running), 5)),
        Some((
            StatusState::Pending,
            "0/5 commits reviewed, review running".into()
        ))
    );
    let finished = review(2, reviewer(), ReviewState::Finished, (0, 0));
    assert_eq!(
        shown(&whole(&[finished, running], 5)).map(|(_, text)| text),
        Some("5/5 commits reviewed, review running".into())
    );
}

#[test]
fn open_findings_fail_the_head_and_count_across_its_reviews() {
    let reviews = [
        review(1, reviewer(), ReviewState::Finished, (3, 1)),
        review(2, Author::User, ReviewState::Finished, (1, 0)),
    ];
    let two = |review: &Review| {
        let mut review = review.clone();
        for thread in &mut review.threads {
            thread.id += 10;
            thread.number.item += 10;
        }
        review
    };
    let reviews = [reviews[0].clone(), two(&reviews[1])];
    assert_eq!(
        shown(&whole(&reviews, 4)),
        Some((
            StatusState::Failure,
            "4/4 commits reviewed, 3 findings open: s1/t2, s1/t3, s1/t11".into()
        ))
    );
    let one = [review(1, reviewer(), ReviewState::Finished, (2, 1))];
    assert_eq!(
        shown(&whole(&one, 1)).map(|(_, text)| text),
        Some("1/1 commit reviewed, 1 finding open: s1/t2".into())
    );
}

#[test]
fn the_description_names_three_open_findings_and_counts_the_rest() {
    let reviews = [review(1, reviewer(), ReviewState::Finished, (5, 0))];
    assert_eq!(
        shown(&whole(&reviews, 1)).map(|(_, text)| text),
        Some("1/1 commit reviewed, 5 findings open: s1/t1, s1/t2, s1/t3 and 2 more".into())
    );
}

#[test]
fn a_finding_another_review_reopened_counts_once() {
    let first = review(1, reviewer(), ReviewState::Finished, (2, 0));
    let mut second = review(2, reviewer(), ReviewState::Finished, (0, 0));
    second.reopened = vec![first.threads[0].clone()];
    assert_eq!(
        shown(&whole(&[first, second], 2)).map(|(_, text)| text),
        Some("2/2 commits reviewed, 2 findings open: s1/t1, s1/t2".into())
    );
}

#[test]
fn a_settled_review_succeeds() {
    let reviews = [review(1, reviewer(), ReviewState::Finished, (2, 2))];
    assert_eq!(
        shown(&whole(&reviews, 2)),
        Some((StatusState::Success, "2/2 commits reviewed".into()))
    );
}

#[test]
fn an_influenced_or_cancelled_reviewer_fails_the_head() {
    let steered = [numbered(influenced(review(
        1,
        reviewer(),
        ReviewState::Finished,
        (0, 0),
    )))];
    assert_eq!(
        shown(&whole(&steered, 2)),
        Some((
            StatusState::Failure,
            "2/2 commits reviewed, reviewer influenced: s4/review7".into()
        ))
    );
    let cancelled = [numbered(review(
        2,
        reviewer(),
        ReviewState::Cancelled,
        (0, 0),
    ))];
    assert_eq!(
        shown(&whole(&cancelled, 2)),
        Some((
            StatusState::Failure,
            "0/2 commits reviewed, review cancelled: s4/review7".into()
        ))
    );
}

#[test]
fn a_series_counts_the_commits_its_reviews_read() {
    let attested = || vec![review(1, reviewer(), ReviewState::Finished, (0, 0))];
    let series = [attested(), attested(), attested(), vec![], vec![]];
    assert_eq!(
        shown(&by_commit(&series)),
        Some((StatusState::Failure, "3/5 commits reviewed".into()))
    );
    let running = vec![review(2, reviewer(), ReviewState::Pending, (0, 0))];
    let series = [attested(), attested(), running];
    assert_eq!(
        shown(&by_commit(&series)),
        Some((
            StatusState::Pending,
            "2/3 commits reviewed, review running".into()
        ))
    );
    let series = [attested(), attested()];
    assert_eq!(
        shown(&by_commit(&series)),
        Some((StatusState::Success, "2/2 commits reviewed".into()))
    );
}

#[test]
fn a_commit_with_only_a_cancelled_review_fails_the_head_while_another_runs() {
    let cancelled = vec![numbered(review(
        1,
        reviewer(),
        ReviewState::Cancelled,
        (0, 0),
    ))];
    let running = vec![review(2, reviewer(), ReviewState::Pending, (0, 0))];
    assert_eq!(
        shown(&by_commit(&[cancelled.clone(), running.clone()])),
        Some((
            StatusState::Failure,
            "0/2 commits reviewed, review cancelled: s4/review7".into()
        ))
    );
    let retried = [cancelled[0].clone(), running[0].clone()];
    assert_eq!(
        shown(&by_commit(&[retried.to_vec(), running])).map(|(state, _)| state),
        Some(StatusState::Pending)
    );
}

#[test]
fn the_status_links_the_deciding_review_where_it_was_published() {
    let published = Review {
        published: Some(Publication::Published {
            url: "https://forge.test/o/r/pulls/3#review-9".into(),
        }),
        ..review(1, reviewer(), ReviewState::Finished, (0, 0))
    };
    let link = |reviews: &[Review]| {
        head_review(&whole(reviews, 1)).and_then(|review| review.status().target_url)
    };
    assert_eq!(
        link(std::slice::from_ref(&published)),
        Some("https://forge.test/o/r/pulls/3#review-9".into())
    );
    let failed = Review {
        published: Some(Publication::Failed {
            error: "refused".into(),
        }),
        ..published
    };
    assert_eq!(link(&[failed]), None);
}

/// A review a generated case describes: who wrote it, how it ended, how
/// many findings it raised and resolved, whether a party steered its
/// reviewer, and whether it reopened an earlier review's first finding.
type Given = (bool, u8, (u32, u32), bool, bool);

fn generated(given: &[Given]) -> Vec<Review> {
    let mut reviews: Vec<Review> = Vec::new();
    for (index, &(by_reviewer, state, (findings, resolved), steered, reopens)) in
        given.iter().enumerate()
    {
        let id = i64::try_from(index).unwrap_or(i64::MAX) + 1;
        let author = if by_reviewer {
            reviewer()
        } else {
            Author::User
        };
        let state = [
            ReviewState::Pending,
            ReviewState::Finished,
            ReviewState::Cancelled,
        ][usize::from(state % 3)];
        let mut review = review(id, author, state, (findings, resolved.min(findings)));
        for thread in &mut review.threads {
            thread.id += id * 100;
        }
        let earlier = reviews.iter().find_map(|review| review.threads.first());
        if let Some(thread) = earlier.filter(|_| reopens) {
            review.reopened = vec![thread.clone()];
        }
        if steered {
            review = influenced(review);
        }
        reviews.push(review);
    }
    reviews
}

fn given() -> impl Strategy<Value = Vec<Vec<Given>>> {
    let review = (
        any::<bool>(),
        0..3u8,
        (0..4u32, 0..4u32),
        any::<bool>(),
        any::<bool>(),
    );
    vec(vec(review, 0..3), 1..4)
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn open_findings_fail_the_head_counting_each_thread_once(given in given()) {
        let reviews: Vec<Vec<Review>> = given.iter().map(|part| generated(part)).collect();
        let parts = by_commit(&reviews);
        let open: BTreeSet<i64> = (reviews.iter().flatten())
            .filter(|review| review.state == ReviewState::Finished)
            .flat_map(Review::unresolved)
            .map(|thread| thread.id)
            .collect();
        let status = head_review(&parts).map(|review| review.status());
        if open.is_empty() {
            let text = status.map(|status| status.description).unwrap_or_default();
            prop_assert!(!text.contains("open"), "{text}");
        } else {
            let status = status.ok_or_else(|| TestCaseError::fail("no status"))?;
            prop_assert_eq!(status.state, StatusState::Failure);
            let count = format!(", {} finding", open.len());
            prop_assert!(status.description.contains(&count), "{}", status.description);
        }
    }

    #[test]
    fn the_series_counts_each_commit_a_finished_review_read(given in given()) {
        let reviews: Vec<Vec<Review>> = given.iter().map(|part| generated(part)).collect();
        let read = (reviews.iter())
            .filter(|part| part.iter().any(|review| review.state == ReviewState::Finished))
            .count();
        if let Some(status) = head_review(&by_commit(&reviews)).map(|review| review.status()) {
            let series = format!("{read}/{} commit", reviews.len());
            prop_assert!(status.description.starts_with(&series), "{}", status.description);
        }
    }

    #[test]
    fn a_head_succeeds_only_once_every_part_is_attested(given in given()) {
        let reviews: Vec<Vec<Review>> = given.iter().map(|part| generated(part)).collect();
        let parts = by_commit(&reviews);
        let every = (parts.iter())
            .all(|part| matches!(attest(part.reviews.iter().copied()), Attestation::Success(_)));
        let state = head_review(&parts).map(|review| review.status().state);
        prop_assert_eq!(state == Some(StatusState::Success), every);
    }
}
