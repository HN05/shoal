//! What a review request does, decided over the reviewer it finds: wake
//! that reviewer, start a new one, or answer with the review it writes.
use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;

use crate::{
    reviews::{ReviewId, ReviewState},
    store::select::ReviewerRow,
};

/// What a request does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    /// Start a new reviewer.
    Start,
    /// Wake the reviewer in the space `reviewer` for a new review.
    Wake { reviewer: SpaceId },
    /// Answer with review `review`, which the reviewer already writes of
    /// the requested commit, or the first of the series it reviews
    /// commit by commit.
    Reviewing { review: ReviewId },
}

/// What a request of a review of `head` does, given the reviewer `found`
/// for it, which is `live` while its space exists: a request for a new
/// reviewer, `fresh`, or one without a live reviewer that nobody but the
/// user influenced starts one; a live reviewer writing a review of `head`
/// answers with that review, and one writing a review of another commit
/// refuses the request until it ends.
pub(crate) fn plan(
    found: Option<&ReviewerRow>,
    live: bool,
    fresh: bool,
    head: &CommitId,
) -> Result<Plan> {
    let Some(found) = found.filter(|found| live && !fresh && !found.influenced) else {
        return Ok(Plan::Start);
    };
    match (found.state, &found.head) {
        (ReviewState::Pending, Some(reviewed)) if reviewed == head => {
            Ok(Plan::Reviewing { review: found.lead })
        }
        (ReviewState::Pending, reviewed) => {
            let reviewed = reviewed.as_ref().map_or("another commit", CommitId::short);
            bail!(
                "its reviewer is still writing {} of {reviewed}; wait for it, or cancel it with \
                 shoal review cancel {}",
                found.selector,
                found.selector
            )
        }
        (ReviewState::Finished | ReviewState::Cancelled, _) => Ok(Plan::Wake {
            reviewer: found.reviewer.clone(),
        }),
    }
}

#[cfg(test)]
mod tests;
