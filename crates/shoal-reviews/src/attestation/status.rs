use std::collections::BTreeSet;

use crate::{
    attestation::{Attestation, attest},
    forge::ci::commit_status::{CommitStatus, StatusState},
    reviews::{Author, Publication, Review, ReviewState},
};

pub const CONTEXT: &str = "shoal/review";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part<'a> {
    pub reviews: Vec<&'a Review>,
    pub commits: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeadReview<'a> {
    standing: Standing,
    reviewed: u64,
    commits: u64,
    link: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    Running,
    Attested,
    FindingsOpen(usize),
    Influenced,
    Cancelled,
    /// No review of the unattested commits was asked.
    PartlyReviewed,
}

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
        link: attested.iter().find_map(published),
    })
}

impl HeadReview<'_> {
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

fn open_findings(parts: &[Part<'_>]) -> usize {
    (parts.iter())
        .flat_map(|part| part.reviews.iter().copied())
        .filter(|review| finished(review))
        .flat_map(Review::unresolved)
        .map(|thread| thread.id)
        .collect::<BTreeSet<_>>()
        .len()
}

fn published<'a>(attestation: &Attestation<'a>) -> Option<&'a str> {
    let review = match *attestation {
        Attestation::Failure(review)
        | Attestation::Pending(review)
        | Attestation::Success(review)
        | Attestation::Unattested {
            influenced: Some(review),
        } => review,
        Attestation::Unattested { influenced: None } => return None,
    };
    match &review.published {
        Some(Publication::Published { url }) => Some(url),
        Some(Publication::Sending { .. } | Publication::Failed { .. }) | None => None,
    }
}

fn finished(review: &Review) -> bool {
    review.state == ReviewState::Finished
}

fn cancelled(review: &Review) -> bool {
    let by_reviewer = matches!(review.author, Author::Reviewer { .. });
    by_reviewer && review.state == ReviewState::Cancelled
}

#[cfg(test)]
mod tests;
