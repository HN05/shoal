use shoal_refs::CommitId;

use crate::reviews::{Author, Review, ReviewState};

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
pub fn attest(reviews: &[Review]) -> Attestation<'_> {
    if let Some(review) = reviews.iter().find(|review| has_unresolved(review)) {
        return Attestation::Failure(review);
    }
    if let Some(review) = reviews.iter().find(|review| is_running(review)) {
        return Attestation::Pending(review);
    }
    let covering = || reviews.iter().rev().filter(|review| review.covers());
    match covering().find(|review| !review.steered()) {
        Some(review) => Attestation::Success(review),
        None => Attestation::Unattested {
            influenced: covering().next(),
        },
    }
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
mod tests;
