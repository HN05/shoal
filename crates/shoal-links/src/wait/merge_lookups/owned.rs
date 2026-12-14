use anyhow::Result;
use shoal_forge::updates::Snapshot;
use shoal_forge_types::{items::reference::ItemRef, updates::SnapshotState};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{model::Relation, time::UnixTime};
use shoal_store::State;

use super::{LookupKind, MergeTarget, follow_merge, lookup_key, owned_prs};
use crate::{
    Links,
    daemon::Daemon,
    wait::records::{CursorKind, ObservedKind, key},
};

#[derive(Default)]
pub struct OwnedMerges {
    pub unseen_assigned: Vec<ItemRef>,
    untracked: Vec<(ItemRef, Snapshot)>,
}

impl OwnedMerges {
    pub fn needs_lookup(&self, target: &MergeTarget) -> bool {
        self.untracked
            .iter()
            .any(|(_, snapshot)| snapshot.base_branch() == Some(&target.default_branch))
    }
}

pub fn owned_merges(state: &State, id: &SpaceId) -> Result<OwnedMerges> {
    let mut merges = OwnedMerges::default();
    for (relation, pull) in owned_prs(state, id)? {
        let reads = retained_reads(state, id, &pull);
        if relation == Relation::Assigned
            && !reads
                .iter()
                .flatten()
                .any(|(status, _)| matches!(status, SnapshotState::Merged | SnapshotState::Closed))
        {
            merges.unseen_assigned.push(pull);
        } else if let Some((status, snapshot)) =
            reads.into_iter().flatten().find(|&(status, snapshot)| {
                status == SnapshotState::Merged && lacks_lookup(state, id, snapshot)
            })
        {
            merges
                .untracked
                .push((pull, snapshot.clone().with_state(Some(status))));
        }
    }
    Ok(merges)
}

fn retained_reads<'a>(
    state: &'a State,
    id: &SpaceId,
    pull: &ItemRef,
) -> [Option<(SnapshotState, &'a Snapshot)>; 2] {
    let item = key(id, pull.url());
    let polled = state
        .get::<ObservedKind>(&item)
        .and_then(|read| Some((read.state?, &read.snapshot)));
    let watched = state
        .get::<CursorKind>(&item)
        .and_then(|read| Some((read.state?, &read.record.snapshot)));
    [polled, watched]
}

fn lacks_lookup(state: &State, id: &SpaceId, snapshot: &Snapshot) -> bool {
    snapshot
        .merge_commit()
        .is_some_and(|commit| state.get::<LookupKind>(&lookup_key(id, commit)).is_none())
}

impl Links {
    pub(in crate::wait) async fn follow_retained_merges(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<()> {
        let merges = owned_merges(&self.store.state(), id)?;
        if merges.untracked.is_empty() {
            return Ok(());
        }
        let Some(target) = self.configured_merge_target(daemon, id).await? else {
            return Ok(());
        };
        if !merges.needs_lookup(&target) {
            return Ok(());
        }
        let id = id.clone();
        let now = UnixTime::now();
        self.store
            .write(move |tx| {
                for (pull, snapshot) in owned_merges(&tx.state(), &id)?.untracked {
                    follow_merge(tx, &id, pull.url(), &snapshot, &target, now)?;
                }
                Ok(())
            })
            .await
    }
}
