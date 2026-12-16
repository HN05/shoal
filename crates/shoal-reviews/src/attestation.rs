use shoal_refs::CommitId;

use crate::git::series::SeriesCommit;
use crate::reviews::{Author, CommitPart, Review, ReviewState};

pub mod status;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attestation<'a> {
    Failure(&'a Review),
    Pending(&'a Review),
    Success(&'a Review),
    /// `influenced` is the newest review that would cover the commit had
    /// nobody steered its reviewer.
    Unattested {
        influenced: Option<&'a Review>,
    },
}

/// Unresolved findings give failure, since a later review settles none of
/// them.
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommitAttestation<'a> {
    pub commit: &'a SeriesCommit,
    pub attestation: Attestation<'a>,
}

/// `whole` are the reviews of the series as one change, which count for
/// each commit.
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

fn reviews_on_its_own(review: &Review, commit: &SeriesCommit) -> bool {
    review.part.is_some()
        && review.head.as_ref() == Some(&commit.commit)
        && review.base.as_ref() == Some(&commit.parent)
}

fn carries_to(review: &Review, commit: &SeriesCommit) -> bool {
    let same = |part: &CommitPart| part.patch_id == commit.patch_id;
    review.part.as_ref().is_some_and(same) && may_carry_over(review, &commit.commit)
}

pub fn may_carry_over(review: &Review, head: &CommitId) -> bool {
    let elsewhere = review
        .head
        .as_ref()
        .is_some_and(|reviewed| reviewed != head);
    elsewhere && review.base.is_some() && review.covers() && !review.steered()
}

fn has_unresolved(review: &Review) -> bool {
    review.state == ReviewState::Finished && review.unresolved().next().is_some()
}

/// A pending review the user or a space writes is its writer's until
/// submitted, and records no commit.
fn is_running(review: &Review) -> bool {
    let by_reviewer = matches!(review.author, Author::Reviewer { .. });
    by_reviewer && review.state == ReviewState::Pending
}

#[cfg(test)]
pub(crate) mod fixtures;
#[cfg(test)]
mod tests;
