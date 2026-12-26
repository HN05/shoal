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

/// What a request finds of the space of the reviewer it found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presence {
    /// Gone, or outside the caller's scope, which never wakes or moves it.
    Absent,
    /// Its worktree is being created, which may wait for a seed build.
    Creating,
    Present,
}

pub(crate) fn plan(
    found: Option<&ReviewerRow>,
    presence: Presence,
    fresh: bool,
    head: &CommitId,
) -> Result<Plan> {
    let live = presence != Presence::Absent;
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
        // A reviewer whose worktree is still being created cannot move to the
        // new commit until the creation ends, so a new one takes the review.
        (ReviewState::Finished | ReviewState::Cancelled, _) if presence == Presence::Creating => {
            Ok(Plan::Start)
        }
        (ReviewState::Finished | ReviewState::Cancelled, _) => Ok(Plan::Wake {
            reviewer: found.reviewer.clone(),
        }),
    }
}

#[cfg(test)]
mod tests;
