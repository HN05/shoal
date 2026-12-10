use std::collections::BTreeSet;

use crate::{
    attestation::{Attestation, attest},
    forge::ci::commit_status::{CommitStatus, StatusState},
    reviews::{Author, Posted, Review, ReviewState},
};

/// The context of the commit status that says what a head's reviews
/// attest.
pub const CONTEXT: &str = "shoal/review";

/// A part of a head's series that its reviews attest together: the whole
/// change, or one commit of it under `[review] unit = "commit"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part<'a> {
    /// The reviews that decide what Shoal attests of it, oldest first.
    pub reviews: Vec<&'a Review>,
    /// How many commits of the series it holds.
    pub commits: u64,
}

/// What the reviews of a head say of it on the forge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeadReview<'a> {
    standing: Standing,
    /// The commits of the series a finished review read.
    reviewed: u64,
    commits: u64,
    /// The posted review the status links.
    link: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    Running,
    Attested,
    FindingsOpen(usize),
    Influenced,
    Cancelled,
    /// Some commits are attested and no review of the others was asked.
    PartlyReviewed,
}

/// What the reviews of a head's `parts` say of it on the forge: failure
/// once one part has open findings, an influenced reviewer or only a
/// cancelled review, else pending while a reviewer writes a review of one,
/// else success once every part is attested; none when nobody asked a
/// reviewer to review any part.
pub fn head_review<'a>(parts: &[Part<'a>]) -> Option<HeadReview<'a>> {
    if parts.is_empty() {
        return None;
    }
    let attested: Vec<Attestation<'a>> = (parts.iter())
        .map(|part| attest(part.reviews.iter().copied()))
        .collect();
    let any = |test: fn(&Attestation<'_>) -> bool| attested.iter().any(test);
    let cancelled_only = |(part, attestation): (&Part<'_>, &Attestation<'_>)| {
        matches!(attestation, Attestation::Unattested { influenced: None })
            && part.reviews.iter().any(|review| cancelled(review))
    };
    let standing = if any(|attestation| matches!(attestation, Attestation::Failure(_))) {
        Standing::FindingsOpen(open_findings(parts))
    } else if any(|attestation| {
        matches!(
            attestation,
            Attestation::Unattested {
                influenced: Some(_)
            }
        )
    }) {
        Standing::Influenced
    } else if parts.iter().zip(&attested).any(cancelled_only) {
        Standing::Cancelled
    } else if any(|attestation| matches!(attestation, Attestation::Pending(_))) {
        Standing::Running
    } else if !any(|attestation| !matches!(attestation, Attestation::Success(_))) {
        Standing::Attested
    } else if any(|attestation| matches!(attestation, Attestation::Success(_))) {
        Standing::PartlyReviewed
    } else {
        return None;
    };
    Some(HeadReview {
        standing,
        reviewed: (parts.iter())
            .filter(|part| part.reviews.iter().any(|review| finished(review)))
            .map(|part| part.commits)
            .sum(),
        commits: parts.iter().map(|part| part.commits).sum(),
        link: attested.iter().find_map(posted),
    })
}

impl HeadReview<'_> {
    /// The status that says it, linking the deciding review where it was
    /// posted.
    pub fn status(&self) -> CommitStatus {
        let state = match self.standing {
            Standing::Running => StatusState::Pending,
            Standing::Attested => StatusState::Success,
            Standing::FindingsOpen(_)
            | Standing::Influenced
            | Standing::Cancelled
            | Standing::PartlyReviewed => StatusState::Failure,
        };
        CommitStatus {
            context: CONTEXT.to_owned(),
            state,
            description: self.description(),
            target_url: self.link.map(str::to_owned),
        }
    }

    /// Such as "3/5 commits reviewed, 2 findings open".
    fn description(&self) -> String {
        let (reviewed, commits) = (self.reviewed, self.commits);
        let unit = if commits == 1 { "commit" } else { "commits" };
        let series = format!("{reviewed}/{commits} {unit} reviewed");
        let standing = match self.standing {
            Standing::Attested | Standing::PartlyReviewed => return series,
            Standing::Running => "review running".to_owned(),
            Standing::FindingsOpen(1) => "1 finding open".to_owned(),
            Standing::FindingsOpen(count) => format!("{count} findings open"),
            Standing::Influenced => "reviewer influenced".to_owned(),
            Standing::Cancelled => "review cancelled".to_owned(),
        };
        format!("{series}, {standing}")
    }
}

/// The threads still open that finished reviews of `parts` raised, each
/// once, though several parts or a later review reopened it.
fn open_findings(parts: &[Part<'_>]) -> usize {
    (parts.iter())
        .flat_map(|part| part.reviews.iter().copied())
        .filter(|review| finished(review))
        .flat_map(Review::unresolved)
        .map(|thread| thread.id)
        .collect::<BTreeSet<_>>()
        .len()
}

/// The URL `attestation`'s review was posted at, if any.
fn posted<'a>(attestation: &Attestation<'a>) -> Option<&'a str> {
    let review = match *attestation {
        Attestation::Failure(review)
        | Attestation::Pending(review)
        | Attestation::Success(review)
        | Attestation::Unattested {
            influenced: Some(review),
        } => review,
        Attestation::Unattested { influenced: None } => return None,
    };
    match &review.posted {
        Some(Posted::Posted { url }) => Some(url),
        Some(Posted::Failed { .. }) | None => None,
    }
}

fn finished(review: &Review) -> bool {
    review.state == ReviewState::Finished
}

/// Whether `review` is a reviewer's that was cancelled, as when its
/// reviewer failed to start.
fn cancelled(review: &Review) -> bool {
    let by_reviewer = matches!(review.author, Author::Reviewer { .. });
    by_reviewer && review.state == ReviewState::Cancelled
}

#[cfg(test)]
mod tests;
