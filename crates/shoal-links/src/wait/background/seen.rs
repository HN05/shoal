//! What a space does about the changes a background poll saw, decided from
//! what the poll's transaction read.
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};

use crate::{
    follow_ups::{FollowUp, FollowUps},
    wait::conflict_cancels::Conflict,
};

/// What a background poll saw change that Shoal acts on.
#[derive(Default)]
pub(super) struct Seen {
    pub merged: bool,
    /// A PR moved into or out of draft.
    pub changed_draft: bool,
    pub lost_assignee: bool,
    /// The PR heads the space owns that the poll newly saw conflict with
    /// their base.
    pub conflicts: Vec<Conflict>,
}

/// What the polled space records of itself that its follow-ups depend on.
pub(super) struct PolledSpace {
    pub id: SpaceId,
    pub repository: Option<RepositoryId>,
    /// Whether it is a workspace on a branch, whose PRs' CI it cancels.
    pub branch: bool,
}

impl Seen {
    /// What `space` does about what the poll saw: sync its repository once
    /// one of its items merged, publish its progress once a PR moved into
    /// or out of draft, settle the agent account on its issues again once
    /// one lost an assignee, since another Shoal acting as the same account
    /// may have taken it off one an agent here works, and cancel the CI of
    /// the PR heads of its branch that newly conflict.
    pub fn follow_ups(self, space: &PolledSpace) -> FollowUps {
        let mut follow_ups = FollowUps::default();
        if let Some(repository) = space.repository.clone().filter(|_| self.merged) {
            follow_ups = follow_ups.then(FollowUp::SyncRepository(repository));
        }
        if self.changed_draft {
            follow_ups = follow_ups.then(FollowUp::PublishProgress(space.id.clone()));
        }
        if self.lost_assignee {
            follow_ups = follow_ups.then(FollowUp::SettleAgents(space.id.clone()));
        }
        if space.branch && !self.conflicts.is_empty() {
            let cancel = FollowUp::CancelConflictingRuns(space.id.clone(), self.conflicts);
            follow_ups = follow_ups.then(cancel);
        }
        follow_ups
    }
}

#[cfg(test)]
mod tests;
