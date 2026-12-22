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

#[derive(Default)]
pub(super) struct Seen {
    pub merged: bool,
    pub changed_draft: bool,
    pub lost_assignee: bool,
    pub conflicts: Vec<Conflict>,
    pub ended: Vec<(String, PrEnd)>,
    pub heads: Vec<PolledHead>,
}

pub(super) struct PolledSpace {
    pub id: SpaceId,
    pub name: SpaceName,
    pub repository: Option<RepositoryId>,
    pub branch: bool,
    /// An agent of its own keeps its activity from its coordinator.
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

    /// The assigned PRs that ended, which a space with an agent of its own
    /// tells its coordinator of, since the coordinator does not receive the
    /// space's activity.
    pub fn ended(&self, space: &PolledSpace) -> Vec<PrEnded> {
        let ended = self.ended.iter().filter(|_| space.own_agent);
        (ended.map(|(url, end)| space.ended(url.clone(), *end))).collect()
    }

    /// The agent account is settled again once an issue lost an assignee,
    /// since another Shoal acting as the same account may have taken it off
    /// one an agent here works.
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
