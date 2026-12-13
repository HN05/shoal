use anyhow::{Result, bail};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;

use crate::{
    reviews::{ReviewId, ReviewState},
    store::select::ReviewerRow,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    Start,
    Wake {
        reviewer: SpaceId,
    },
    /// For a series reviewed commit by commit, the first review.
    Reviewing {
        review: ReviewId,
    },
}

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
