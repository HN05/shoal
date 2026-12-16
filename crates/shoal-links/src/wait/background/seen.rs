//! What a space does about the changes a background poll saw, decided from
//! what the poll's transaction read.
use shoal_forge::updates::Snapshot;
use shoal_forge_types::{
    items::{link::LinkKind, reference::ItemRef},
    updates::{Update, UpdateKind},
};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{model::Relation, space_names::SpaceName};

use crate::{
    follow_ups::{FollowUp, FollowUps},
    head_statuses::PolledHead,
    wait::{
        conflict_cancels::Conflict,
        pr_ends::{PrEnd, PrEnded},
    },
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
    /// The assigned PRs the poll saw merge or close unmerged, by URL.
    pub ended: Vec<(String, PrEnd)>,
    /// The heads of the open PRs the space owns, whose review status the
    /// poll checks each time.
    pub heads: Vec<PolledHead>,
}

/// What the polled space records of itself that its follow-ups depend on.
pub(super) struct PolledSpace {
    pub id: SpaceId,
    pub name: SpaceName,
    pub repository: Option<RepositoryId>,
    /// Whether it is a workspace on a branch, whose PRs' CI it cancels.
    pub branch: bool,
    /// Whether it has an agent of its own, which keeps its activity from
    /// its coordinator.
    pub own_agent: bool,
}

impl Seen {
    pub fn activity(
        &mut self,
        relation: Relation,
        item: &ItemRef,
        previous: Option<&Snapshot>,
        current: &Snapshot,
    ) -> Vec<Update> {
        let changes = previous
            .map(|read| read.changes(current, item.url()))
            .unwrap_or_default();
        if relation == Relation::Related || item.kind() == LinkKind::Ci {
            return changes;
        }
        self.heads.extend(PolledHead::of(item, current));
        if let Some(previous) = previous {
            self.changed_draft |= previous.draft_changed(current);
            self.lost_assignee |= previous.assignee_removed(current);
        }
        for update in &changes {
            self.owned_change(item, current, update.kind);
            if relation == Relation::Assigned
                && let Some(end) = PrEnd::of(item.kind(), update.kind)
            {
                self.ended.push((item.to_string(), end));
            }
        }
        match relation {
            Relation::Opened => Vec::new(),
            _ => changes,
        }
    }

    fn owned_change(&mut self, item: &ItemRef, current: &Snapshot, kind: UpdateKind) {
        self.merged |= kind == UpdateKind::Merged;
        if kind == UpdateKind::MergeConflict
            && let Some(head) = current
                .head()
                .filter(|head| current.conflict_reported_at(head))
        {
            self.conflicts.push(Conflict {
                pr: item.clone(),
                head: head.clone(),
            });
        }
    }

    /// What `space` does about what the poll saw: sync its repository once
    /// one of its items merged, publish its progress once a PR moved into
    /// or out of draft, settle the agent account on its issues again once
    /// one lost an assignee, since another Shoal acting as the same account
    /// may have taken it off one an agent here works, and cancel the CI of
    /// the PR heads of its branch that newly conflict. A space with an agent
    /// of its own tells its coordinator of each assigned PR that ended,
    /// whose activity the coordinator does not receive. The heads of its
    /// open PRs get the review status they lack, and their published
    /// findings sync with their forge threads.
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
        let ended = self.ended.into_iter().filter(|_| space.own_agent);
        for (url, end) in ended {
            follow_ups = follow_ups.then(FollowUp::TellPrEnded(space.ended(url, end)));
        }
        if !self.heads.is_empty() {
            let sync = FollowUp::SyncReviews(space.id.clone(), self.heads.clone());
            let post = FollowUp::PostHeadStatuses(space.id.clone(), self.heads);
            follow_ups = follow_ups.then(post).then(sync);
        }
        follow_ups
    }
}

impl PolledSpace {
    fn ended(&self, url: String, end: PrEnd) -> PrEnded {
        PrEnded {
            id: self.id.clone(),
            name: self.name.clone(),
            url,
            end,
        }
    }
}

#[cfg(test)]
mod tests;
