use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_ids::worktree_ids::{WorktreeId, WorktreeNumber};
use shoal_store::kinds::{Index, Reference};
use shoal_store::{Key, State, Write};

use crate::config::modes::ModeName;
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
    pub(crate) number: WorktreeNumber,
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
    pub(crate) worker: Option<KeptWorker>,
    pub(crate) removed_at: UnixTime,
    pub(crate) expires_at: UnixTime,
}

/// The space whose agent worked in the worktree, with the mode its agents
/// ran in there, which its conversion into a chat replaced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct KeptWorker {
    pub(crate) space_id: SpaceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mode: Option<ModeName>,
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
            number: shoal_store::spaces::worktree_number(&state, &checkpoint.worktree_id)
                .unwrap_or_default(),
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
            worker: worker.map(|space_id| KeptWorker {
                mode: (shoal_store::spaces::space(&state, &space_id))
                    .and_then(|space| space.record.mode.clone()),
                space_id,
            }),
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

/// Keeps the record of the removed worktree `id`, while there is one, and
/// the worktree's checkpoints until at least `until`, as the restore of a
/// space that held it claims them.
pub(crate) fn keep_until(tx: &Write<'_>, id: &WorktreeId, until: UnixTime) {
    let Some(mut removed) = read(&tx.state(), id) else {
        return;
    };
    crate::workspace::checkpoints::keep_until(tx, id, until);
    removed.expires_at = removed.expires_at.max(until);
    tx.put(&RemovedWorktreeWriter::new(), removed);
}

/// Forgets the record of `id`, as its restore does.
pub(crate) fn forget(tx: &Write<'_>, id: &WorktreeId) {
    tx.remove(&RemovedWorktreeWriter::new(), &Key::new(id.as_str()));
}

/// The numbers of the removed worktrees, which no other worktree takes
/// while their records last.
pub(crate) fn numbers(state: &State) -> impl Iterator<Item = WorktreeNumber> + '_ {
    (state.all::<RemovedWorktreeKind>()).map(|removed| removed.number)
}

/// The record of the removed worktree whose number was `number`.
pub(crate) fn numbered(state: &State, number: WorktreeNumber) -> Option<RemovedWorktree> {
    (state.all::<RemovedWorktreeKind>())
        .find(|removed| removed.number == number)
        .cloned()
}

/// Gives each space still here that had access to the removed worktree
/// `id` that access back with its hold, and the worktree the fork PR it
/// built on, and forgets its record, in the transaction that records the
/// worktree again, so no crash leaves its restore halfway.
pub(crate) fn give_back(tx: &Write<'_>, id: &WorktreeId) {
    let Some(removed) = read(&tx.state(), id) else {
        return;
    };
    crate::spaces::records::update_worktree(tx, id, |row| row.builds_on = removed.builds_on);
    for kept in &removed.accesses {
        if shoal_store::spaces::exists(&tx.state(), &kept.space_id) {
            crate::accesses::records::grant(tx, &kept.space_id, id, kept.access, kept.hold);
        }
    }
    forget(tx, id);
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
