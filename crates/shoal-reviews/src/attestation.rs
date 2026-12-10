use shoal_refs::CommitId;

use crate::git::series::SeriesCommit;
use crate::reviews::{Author, CommitPart, Review, ReviewState};

pub mod status;

/// What the reviews of a commit attest of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attestation<'a> {
    /// A finished review of it has findings or comments to resolve.
    Failure(&'a Review),
    /// A reviewer still writes a review of it.
    Pending(&'a Review),
    /// A finished review covers it that nobody but the user influenced, or
    /// that the user vouched for.
    Success(&'a Review),
    /// No review attests it. `influenced` is the newest that would cover
    /// it had nobody steered its reviewer; none when no review would.
    Unattested { influenced: Option<&'a Review> },
}

/// What `reviews`, those of one commit oldest first, attest of it: any with
/// unresolved findings gives failure, since a later review settles none of
/// them; else any a reviewer still writes gives pending; else success when
/// a review covers it that nobody but the user influenced, or that the user
/// vouched for.
pub fn attest<'a, I>(reviews: I) -> Attestation<'a>
where
    I: IntoIterator<Item = &'a Review>,
    I::IntoIter: Clone + DoubleEndedIterator,
{
    let reviews = reviews.into_iter();
    if let Some(review) = reviews.clone().find(|review| has_unresolved(review)) {
        return Attestation::Failure(review);
    }
    if let Some(review) = reviews.clone().find(|review| is_running(review)) {
        return Attestation::Pending(review);
    }
    let covering = || reviews.clone().rev().filter(|review| review.covers());
    match covering().find(|review| !review.steered()) {
        Some(review) => Attestation::Success(review),
        None => Attestation::Unattested {
            influenced: covering().next(),
        },
    }
}

/// What the reviews of a series attest of one commit that is not attested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitAttestation<'a> {
    pub commit: &'a SeriesCommit,
    pub attestation: Attestation<'a>,
}

/// What the reviews of a series attest of it, reviewed commit by commit:
/// the first commit of `series` they do not attest, none when they attest
/// every one. `whole` are the reviews of the series as one change, which
/// count for each commit; `reviews` are the workspace's, oldest first.
pub fn attest_series<'a>(
    series: &'a [SeriesCommit],
    whole: &[&'a Review],
    reviews: &'a [Review],
) -> Option<CommitAttestation<'a>> {
    (series.iter())
        .map(|commit| CommitAttestation {
            commit,
            attestation: attest(of_commit(commit, whole, reviews)),
        })
        .find(|commit| !matches!(commit.attestation, Attestation::Success(_)))
}

/// The reviews that decide what Shoal attests of `commit`, oldest first:
/// `whole`, the reviews of `commit` on its own among `reviews`, and when
/// those leave it unattested, the reviews of another commit that made the
/// same changes and [`may_carry_over`] to it.
pub(crate) fn of_commit<'a>(
    commit: &SeriesCommit,
    whole: &[&'a Review],
    reviews: &'a [Review],
) -> Vec<&'a Review> {
    let own = (reviews.iter()).filter(|review| reviews_on_its_own(review, commit));
    let mut found: Vec<&Review> = whole.iter().copied().chain(own).collect();
    if matches!(
        attest(found.iter().copied()),
        Attestation::Unattested { .. }
    ) {
        found.extend(reviews.iter().filter(|review| carries_to(review, commit)));
    }
    found.sort_by_key(|review| review.id);
    found
}

/// Whether `review` reviews `commit` on its own, against its parent.
fn reviews_on_its_own(review: &Review, commit: &SeriesCommit) -> bool {
    review.part.is_some()
        && review.head.as_ref() == Some(&commit.commit)
        && review.base.as_ref() == Some(&commit.parent)
}

/// Whether `review`, of one commit of another series, attests `commit`,
/// which makes the same changes.
fn carries_to(review: &Review, commit: &SeriesCommit) -> bool {
    let same = |part: &CommitPart| part.patch_id == commit.patch_id;
    review.part.as_ref().is_some_and(same) && may_carry_over(review, &commit.commit)
}

/// Whether `review`, of another commit than `head`, would attest `head`
/// were `head` to replay the series it reviewed: it ended covering its
/// commit, nobody but the user influenced its reviewer, and it records the
/// commit its series starts from.
pub fn may_carry_over(review: &Review, head: &CommitId) -> bool {
    let elsewhere = review
        .head
        .as_ref()
        .is_some_and(|reviewed| reviewed != head);
    elsewhere && review.base.is_some() && review.covers() && !review.steered()
}

/// Whether `review` ended with threads it opened or reopened still open.
fn has_unresolved(review: &Review) -> bool {
    review.state == ReviewState::Finished && review.unresolved().next().is_some()
}

/// Whether a reviewer still writes `review`. A pending review the user or a
/// space writes is its writer's until submitted, and records no commit.
fn is_running(review: &Review) -> bool {
    let by_reviewer = matches!(review.author, Author::Reviewer { .. });
    by_reviewer && review.state == ReviewState::Pending
}

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;
