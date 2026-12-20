use std::collections::BTreeMap;

use shoal_selectors::Selector;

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadReview<'a> {
    standing: Standing<'a>,
    reviewed: u64,
    commits: u64,
    link: Option<&'a str>,
}

/// What the head's status waits for, named by selector so that the forge's
/// description says which thread or review to act on.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Standing<'a> {
    Running,
    Attested,
    FindingsOpen(Vec<Selector>),
    Influenced(&'a Review),
    Cancelled(&'a Review),
    /// No review of the unattested commits was asked.
    PartlyReviewed,
}

/// How many open findings the description names before it counts the rest.
const NAMED_FINDINGS: usize = 3;

pub fn head_review<'a>(parts: &[Part<'a>]) -> Option<HeadReview<'a>> {
    if parts.is_empty() {
        return None;
    }
    let attested: Vec<Attestation<'a>> = (parts.iter())
        .map(|part| attest(part.reviews.iter().copied()))
        .collect();
    let any = |test: fn(&Attestation<'_>) -> bool| attested.iter().any(test);
    let standing = if any(|attestation| matches!(attestation, Attestation::Failure(_))) {
        Standing::FindingsOpen(open_findings(parts))
    } else if let Some(review) = attested.iter().find_map(influenced) {
        Standing::Influenced(review)
    } else if let Some(review) = parts.iter().zip(&attested).find_map(cancelled_only) {
        Standing::Cancelled(review)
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
            | Standing::Influenced(_)
            | Standing::Cancelled(_)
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
        let standing = match &self.standing {
            Standing::Attested | Standing::PartlyReviewed => return series,
            Standing::Running => "review running".to_owned(),
            Standing::FindingsOpen(threads) => findings_open(threads),
            Standing::Influenced(review) => format!("reviewer influenced: {}", review.selector()),
            Standing::Cancelled(review) => format!("review cancelled: {}", review.selector()),
        };
        format!("{series}, {standing}")
    }
}

fn findings_open(threads: &[Selector]) -> String {
    let count = match threads.len() {
        1 => "1 finding open".to_owned(),
        count => format!("{count} findings open"),
    };
    let named: Vec<String> = (threads.iter().take(NAMED_FINDINGS))
        .map(Selector::to_string)
        .collect();
    let rest = match threads.len().saturating_sub(NAMED_FINDINGS) {
        0 => String::new(),
        more => format!(" and {more} more"),
    };
    format!("{count}: {}{rest}", named.join(", "))
}

/// The open findings of the head's finished reviews, each once, oldest
/// thread first.
fn open_findings(parts: &[Part<'_>]) -> Vec<Selector> {
    (parts.iter())
        .flat_map(|part| part.reviews.iter().copied())
        .filter(|review| finished(review))
        .flat_map(Review::unresolved)
        .map(|thread| (thread.id, thread.number.thread()))
        .collect::<BTreeMap<_, _>>()
        .into_values()
        .collect()
}

fn influenced<'a>(attestation: &Attestation<'a>) -> Option<&'a Review> {
    match *attestation {
        Attestation::Unattested { influenced } => influenced,
        Attestation::Failure(_) | Attestation::Pending(_) | Attestation::Success(_) => None,
    }
}

/// The newest cancelled review of a part that has no other review to
/// attest it.
fn cancelled_only<'a>((part, attestation): (&Part<'a>, &Attestation<'a>)) -> Option<&'a Review> {
    match attestation {
        Attestation::Unattested { influenced: None } => part
            .reviews
            .iter()
            .rfind(|review| cancelled(review))
            .copied(),
        Attestation::Failure(_)
        | Attestation::Pending(_)
        | Attestation::Success(_)
        | Attestation::Unattested {
            influenced: Some(_),
        } => None,
    }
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
