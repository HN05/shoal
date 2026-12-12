//! The records of checkpoints: each workspace's checkpoints, which outlive
//! the workspace until they expire, and go with their repository.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    checkpoint_numbers::CheckpointNumber, repository_ids::RepositoryId, worktree_ids::WorktreeId,
};
use shoal_refs::{BranchName, CommitId};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::repositories::RepositoryKind;
use shoal_store::{Key, State, Write};

use crate::model::{Checkpoint, CheckpointCause};
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A checkpoint of a worktree, live or removed.
    pub(crate) CheckpointKind(StoredCheckpoint) kind checkpoints {
        const REFERENCES: &'static [Reference<StoredCheckpoint>] = &[Reference::kind::<RepositoryKind>(
            "repository",
            |checkpoint| Some(Key::new(checkpoint.repository_id.as_str())),
            OnRemove::Cascade,
        )];
        const INDEXES: &'static [Index<StoredCheckpoint>] = &[BY_WORKTREE, BY_REPOSITORY];

        fn key(checkpoint: &StoredCheckpoint) -> Key {
            key(&checkpoint.worktree_id, checkpoint.number)
        }
    }
    schema = crate::SCHEMA;
    writer = CheckpointWriter;
    samples = tests::samples();
}

/// The checkpoints of each worktree.
const BY_WORKTREE: Index<StoredCheckpoint> = Index {
    name: "by_worktree",
    key: |checkpoint| Some(Key::new(checkpoint.worktree_id.as_str())),
};

/// The checkpoints of each repository.
const BY_REPOSITORY: Index<StoredCheckpoint> = Index {
    name: "by_repository",
    key: |checkpoint| Some(Key::new(checkpoint.repository_id.as_str())),
};

/// A checkpoint as its record keeps it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredCheckpoint {
    worktree_id: WorktreeId,
    number: CheckpointNumber,
    repository_id: RepositoryId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    cause: CheckpointCause,
    branch: Option<BranchName>,
    head: CommitId,
    commit: CommitId,
    files_omitted: bool,
    created_at: UnixTime,
    expires_at: UnixTime,
}

impl StoredCheckpoint {
    /// The worktree it is a checkpoint of.
    pub(crate) fn worktree_id(&self) -> &WorktreeId {
        &self.worktree_id
    }
}

impl From<Checkpoint> for StoredCheckpoint {
    fn from(checkpoint: Checkpoint) -> Self {
        let Checkpoint {
            worktree_id,
            repository_id,
            number,
            name,
            cause,
            branch,
            head,
            commit,
            files_omitted,
            created_at,
            expires_at,
        } = checkpoint;
        Self {
            worktree_id,
            number,
            repository_id,
            name,
            cause,
            branch,
            head,
            commit,
            files_omitted,
            created_at,
            expires_at,
        }
    }
}

impl From<StoredCheckpoint> for Checkpoint {
    fn from(stored: StoredCheckpoint) -> Self {
        let StoredCheckpoint {
            worktree_id,
            number,
            repository_id,
            name,
            cause,
            branch,
            head,
            commit,
            files_omitted,
            created_at,
            expires_at,
        } = stored;
        Self {
            worktree_id,
            repository_id,
            number,
            name,
            cause,
            branch,
            head,
            commit,
            files_omitted,
            created_at,
            expires_at,
        }
    }
}

/// The key of the checkpoint `number` of the worktree `worktree_id`,
/// padded so that a worktree's checkpoints sort by number.
fn key(worktree_id: &WorktreeId, number: CheckpointNumber) -> Key {
    Key::of(&[worktree_id.as_str(), &format!("{:020}", number.get())])
}

/// Record `checkpoint`, replacing the one of its worktree and number.
pub(crate) fn put(tx: &Write<'_>, checkpoint: &Checkpoint) {
    tx.put(&CheckpointWriter::new(), checkpoint.clone().into());
}

/// Forget the checkpoint `number` of the worktree `worktree_id`.
pub(crate) fn forget(tx: &Write<'_>, worktree_id: &WorktreeId, number: CheckpointNumber) {
    tx.remove(&CheckpointWriter::new(), &key(worktree_id, number));
}

/// The checkpoint `number` of the worktree `worktree_id`, kept or not.
pub(crate) fn get(
    state: &State,
    worktree_id: &WorktreeId,
    number: CheckpointNumber,
) -> Option<Checkpoint> {
    let stored = state.get::<CheckpointKind>(&key(worktree_id, number))?;
    Some(stored.clone().into())
}

/// The checkpoints of the worktree `worktree_id`, kept or not, oldest
/// first.
pub(crate) fn of_worktree(state: &State, worktree_id: &WorktreeId) -> Vec<Checkpoint> {
    let index = Key::new(worktree_id.as_str());
    let mut checkpoints: Vec<Checkpoint> = (state.find::<CheckpointKind>(&BY_WORKTREE, &index))
        .map(|stored| stored.clone().into())
        .collect();
    checkpoints.sort_by_key(|checkpoint| checkpoint.number);
    checkpoints
}

/// Whether the worktree `worktree_id` has a checkpoint, kept or not.
pub(crate) fn any_of_worktree(state: &State, worktree_id: &WorktreeId) -> bool {
    let index = Key::new(worktree_id.as_str());
    (state.find::<CheckpointKind>(&BY_WORKTREE, &index))
        .next()
        .is_some()
}

/// The checkpoints of the repository `repository_id`, kept or not.
pub(crate) fn of_repository(state: &State, repository_id: &RepositoryId) -> Vec<Checkpoint> {
    let index = Key::new(repository_id.as_str());
    (state.find::<CheckpointKind>(&BY_REPOSITORY, &index))
        .map(|stored| stored.clone().into())
        .collect()
}

#[cfg(test)]
mod tests;
