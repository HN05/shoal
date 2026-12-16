//! The records of worktrees `shoal worktree rm` removed for every space
//! with access to them, which `shoal restore` brings back with each access
//! and hold for the spaces that still exist. See
//! `docs/design/spaces.md#removing-a-worktree`.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::kinds::{Index, Reference};
use shoal_store::{Key, State, Write};

use crate::forge::numbers::PullNumber;
use crate::model::{Access, Base, Head, KeptWorktree};
use crate::time::UnixTime;
use shoal_ids::checkpoint_numbers::CheckpointNumber;

shoal_store::stored_record! {
    /// A worktree removed for every space with access to it, kept for its
    /// restore.
    pub(crate) RemovedWorktreeKind(RemovedWorktree) kind worktree_removals {
        const REFERENCES: &'static [Reference<RemovedWorktree>] = &[];
        const INDEXES: &'static [Index<RemovedWorktree>] = &[];

        fn key(removed: &RemovedWorktree) -> Key {
            Key::new(removed.worktree_id.as_str())
        }

        fn space(_removed: &RemovedWorktree) -> Option<SpaceId> {
            None
        }
    }
    schema = crate::SCHEMA;
    writer = RemovedWorktreeWriter;
    samples = tests::samples();
}

/// What the record keeps of a removed worktree: the number of its removal
/// checkpoint, which the worktree's checkpoints keep, its branch or commit
/// and base, the accesses its removal ended, and the space whose agent
/// worked there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct RemovedWorktree {
    pub(crate) worktree_id: WorktreeId,
    pub(crate) repository_id: RepositoryId,
    pub(crate) checkpoint: CheckpointNumber,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) base: Option<Base>,
    #[serde(flatten)]
    pub(crate) head: Head,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) builds_on: Option<PullNumber>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) setup_skipped: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) accesses: Vec<KeptAccess>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) worker: Option<SpaceId>,
    pub(crate) removed_at: UnixTime,
    pub(crate) expires_at: UnixTime,
}

/// An access the worktree's removal ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct KeptAccess {
    pub(crate) space_id: SpaceId,
    pub(crate) access: Access,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) hold: bool,
}

/// Keeps the worktree at the checkpoint `kept` for its restore, with every
/// access to it and its `worker`, until the checkpoint expires.
pub(crate) fn keep(tx: &Write<'_>, kept: &KeptWorktree, worker: Option<SpaceId>) {
    let state = tx.state();
    let checkpoint = &kept.checkpoint;
    let accesses = crate::accesses::records::accessors(&state, &checkpoint.worktree_id);
    tx.put(
        &RemovedWorktreeWriter::new(),
        RemovedWorktree {
            worktree_id: checkpoint.worktree_id.clone(),
            repository_id: checkpoint.repository_id.clone(),
            checkpoint: checkpoint.number,
            base: kept.base.clone(),
            head: kept.head.clone(),
            builds_on: kept.builds_on,
            setup_skipped: kept.setup_skipped,
            accesses: (accesses.into_iter())
                .map(|access| KeptAccess {
                    space_id: access.space,
                    access: access.access,
                    hold: access.hold,
                })
                .collect(),
            worker,
            removed_at: UnixTime::now(),
            expires_at: checkpoint.expires_at,
        },
    );
}

/// The record of the removed worktree `id`.
pub(crate) fn read(state: &State, id: &WorktreeId) -> Option<RemovedWorktree> {
    state
        .get::<RemovedWorktreeKind>(&Key::new(id.as_str()))
        .cloned()
}

/// Forgets the record of `id`, as its restore does.
pub(crate) fn forget(tx: &Write<'_>, id: &WorktreeId) {
    tx.remove(&RemovedWorktreeWriter::new(), &Key::new(id.as_str()));
}

/// Whether a record keeps the checkpoint of the worktree `id`.
pub(crate) fn keeps(state: &State, id: &WorktreeId) -> bool {
    read(state, id).is_some()
}

/// Forgets the records that expired at `now`.
pub(crate) fn forget_expired(tx: &Write<'_>, now: UnixTime) {
    let expired: Vec<WorktreeId> = (tx.state().all::<RemovedWorktreeKind>())
        .filter(|removed| removed.expires_at <= now)
        .map(|removed| removed.worktree_id.clone())
        .collect();
    for id in &expired {
        forget(tx, id);
    }
}

#[cfg(test)]
mod tests;
