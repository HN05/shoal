use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::subscriptions::changes::Affected;
use shoal_refs::{BranchName, CommitId};
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::workspace_records::WorkspaceKind;
use shoal_store::{Key, State, Write};

use super::{WorktreeCopy, homeless::HomeGone};

shoal_store::stored_record! {
    /// This machine's replica of a worktree whose home is another machine.
    pub(crate) ReplicaKind(StoredReplica) kind worktree_replicas {
        const REFERENCES: &'static [Reference<StoredReplica>] = &[
            Reference::kind::<WorkspaceKind>("worktree",
                |replica| Some(Key::new(replica.worktree_id.as_str())),
                OnRemove::Cascade,
            ),
        ];

        fn key(replica: &StoredReplica) -> Key {
            Key::new(replica.worktree_id.as_str())
        }

        fn affects(_state: &State, replica: &StoredReplica) -> Vec<Affected> {
            vec![Affected::Worktree(replica.worktree_id.clone())]
        }
    }
    schema = crate::SCHEMA;
    writer = ReplicaWriter;
    samples = tests::replicas();
}

shoal_store::stored_record! {
    /// A replica that another machine has of a worktree whose home is this
    /// machine.
    pub(crate) ElsewhereKind(StoredElsewhere) kind replicas_elsewhere {
        const REFERENCES: &'static [Reference<StoredElsewhere>] = &[
            Reference::kind::<WorkspaceKind>("worktree",
                |replica| Some(Key::new(replica.worktree_id.as_str())),
                OnRemove::Cascade,
            ),
        ];
        const INDEXES: &'static [Index<StoredElsewhere>] = &[BY_WORKTREE];

        fn key(replica: &StoredElsewhere) -> Key {
            elsewhere_key(&replica.worktree_id, &replica.machine)
        }
    }
    schema = crate::SCHEMA;
    writer = ElsewhereWriter;
    samples = tests::elsewhere();
}

/// The snapshot of its home that a replica was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredReplica {
    pub worktree_id: WorktreeId,
    pub home: MemberId,
    /// The home's HEAD.
    pub head: CommitId,
    /// The home's branch, which the replica does not check out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchName>,
    /// A commit on `head` of the home's uncommitted and untracked files.
    pub files: CommitId,
    /// The home's sequence number of the changes `files` holds, from which
    /// the replica syncs; none for a replica made before copies synced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced: Option<shoal_protocol::file_sync::Version>,
    /// Set once the home no longer has the worktree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_gone: Option<HomeGone>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredElsewhere {
    pub worktree_id: WorktreeId,
    pub machine: MemberId,
}

const BY_WORKTREE: Index<StoredElsewhere> = Index {
    name: "by_worktree",
    key: |replica| Some(Key::new(replica.worktree_id.as_str())),
};

fn elsewhere_key(worktree: &WorktreeId, machine: &MemberId) -> Key {
    Key::of(&[worktree.as_str(), machine.as_str()])
}

pub fn copy_of(state: &State, worktree: &WorktreeId) -> WorktreeCopy {
    match state.get::<ReplicaKind>(&Key::new(worktree.as_str())) {
        Some(_) => WorktreeCopy::Replica,
        None => WorktreeCopy::Home,
    }
}

pub fn replica(state: &State, worktree: &WorktreeId) -> Option<StoredReplica> {
    state
        .get::<ReplicaKind>(&Key::new(worktree.as_str()))
        .cloned()
}

pub fn all(state: &State) -> Vec<StoredReplica> {
    state.all::<ReplicaKind>().cloned().collect()
}

/// The worktrees this machine has replicas of whose home is `home`.
pub fn replicas_of(state: &State, home: &MemberId) -> Vec<WorktreeId> {
    (state.all::<ReplicaKind>())
        .filter(|replica| replica.home == *home)
        .map(|replica| replica.worktree_id.clone())
        .collect()
}

/// The snapshots this machine's replicas in `repository` were made from.
pub fn snapshots_in(state: &State, repository: &RepositoryId) -> Vec<CommitId> {
    (state.all::<ReplicaKind>())
        .filter(|replica| {
            shoal_store::spaces::worktree_row(state, &replica.worktree_id)
                .is_some_and(|row| row.repository_id == *repository)
        })
        .map(|replica| replica.files.clone())
        .collect()
}

pub fn record_replica(tx: &Write<'_>, replica: StoredReplica) {
    tx.put(&ReplicaWriter::new(), replica);
}

/// The machines with a replica of `worktree`, whose home is this machine.
pub fn machines_with(state: &State, worktree: &WorktreeId) -> Vec<MemberId> {
    let index = Key::new(worktree.as_str());
    (state.find::<ElsewhereKind>(&BY_WORKTREE, &index))
        .map(|replica| replica.machine.clone())
        .collect()
}

/// The worktrees of this machine that `machine` has replicas of.
pub fn replicated_on(state: &State, machine: &MemberId) -> Vec<WorktreeId> {
    (state.all::<ElsewhereKind>())
        .filter(|replica| replica.machine == *machine)
        .map(|replica| replica.worktree_id.clone())
        .collect()
}

pub fn record_elsewhere(tx: &Write<'_>, worktree: &WorktreeId, machine: &MemberId) {
    let replica = StoredElsewhere {
        worktree_id: worktree.clone(),
        machine: machine.clone(),
    };
    tx.put(&ElsewhereWriter::new(), replica);
}

pub fn forget_elsewhere(tx: &Write<'_>, worktree: &WorktreeId, machine: &MemberId) {
    tx.remove(&ElsewhereWriter::new(), &elsewhere_key(worktree, machine));
}

#[cfg(test)]
mod tests;
