use std::collections::{BTreeMap, BTreeSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::member_ids::MemberId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::file_sync::Blob;
use shoal_protocol::subscriptions::changes::Affected;
use shoal_store::kinds::{OnRemove, Reference};
use shoal_store::workspace_records::WorkspaceKind;
use shoal_store::{Key, State, Write};

use super::decide::{Synced, Taken, Version};

/// What a file holds, absent once deleted.
pub type Content = Option<Blob>;

shoal_store::stored_record! {
    /// The order a worktree's home gives the changes of its files, once
    /// another machine has a replica of it.
    pub(crate) HomeKind(StoredHome) kind worktree_sync_homes {
        const REFERENCES: &'static [Reference<StoredHome>] = &[
            Reference::kind::<WorkspaceKind>("worktree",
                |home| Some(Key::new(home.worktree_id.as_str())),
                OnRemove::Cascade,
            ),
        ];

        fn key(home: &StoredHome) -> Key {
            Key::new(home.worktree_id.as_str())
        }

        fn affects(_state: &State, _home: &StoredHome) -> Vec<Affected> {
            Vec::new()
        }
    }
    schema = crate::SCHEMA;
    writer = HomeWriter;
    samples = tests::homes();
}

shoal_store::stored_record! {
    /// How far this machine's replica of a worktree took its home's files.
    pub(crate) ReplicaSyncKind(StoredReplicaSync) kind worktree_sync_replicas {
        const REFERENCES: &'static [Reference<StoredReplicaSync>] = &[
            Reference::kind::<WorkspaceKind>("worktree",
                |replica| Some(Key::new(replica.worktree_id.as_str())),
                OnRemove::Cascade,
            ),
        ];

        fn key(replica: &StoredReplicaSync) -> Key {
            Key::new(replica.worktree_id.as_str())
        }

        fn affects(_state: &State, _replica: &StoredReplicaSync) -> Vec<Affected> {
            Vec::new()
        }
    }
    schema = crate::SCHEMA;
    writer = ReplicaSyncWriter;
    samples = tests::replicas();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredHome {
    pub worktree_id: WorktreeId,
    pub seq: Version,
    /// The tree of the files as of `seq`.
    pub tree: String,
    /// The version of each file a change set wrote. Every other file is at
    /// version 0.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub versions: BTreeMap<String, Version>,
    /// The change of each file the home last applied from each machine.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub taken: BTreeMap<MemberId, BTreeMap<String, Taken<Content>>>,
}

impl StoredHome {
    pub fn version_of(&self, path: &str) -> Version {
        self.versions.get(path).copied().unwrap_or(0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredReplicaSync {
    pub worktree_id: WorktreeId,
    /// The home's sequence number this replica took every change up to,
    /// but for those it held back.
    pub seen: Version,
    /// The home's sequence number when it sent the snapshot the replica
    /// was made from, the version of each file it took no change of.
    pub base: Version,
    /// The tree of the files as the replica last took them.
    pub tree: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub versions: BTreeMap<String, Version>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub held_back: BTreeSet<String>,
    /// The save of each file that went aside while its path blocked the
    /// write that followed, which is kept and told once.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set_aside: BTreeMap<String, Content>,
}

impl StoredReplicaSync {
    pub fn made_from(worktree: &WorktreeId, base: Version, tree: String) -> Self {
        Self {
            worktree_id: worktree.clone(),
            seen: base,
            base,
            tree,
            versions: BTreeMap::new(),
            held_back: BTreeSet::new(),
            set_aside: BTreeMap::new(),
        }
    }

    pub fn version_of(&self, path: &str) -> Version {
        self.versions.get(path).copied().unwrap_or(self.base)
    }

    /// Takes the home's `file` as the replica's own.
    pub fn take(&mut self, path: &str, file: &Synced<Content>) {
        self.versions.insert(path.to_owned(), file.version);
        self.held_back.remove(path);
    }
}

pub fn home(state: &State, worktree: &WorktreeId) -> Option<StoredHome> {
    (state.get::<HomeKind>(&Key::new(worktree.as_str()))).cloned()
}

pub fn record_home(tx: &Write<'_>, home: StoredHome) {
    tx.put(&HomeWriter::new(), home);
}

/// As a home whose copies started syncing only now.
#[cfg(test)]
pub(crate) fn forget_home(tx: &Write<'_>, worktree: &WorktreeId) {
    tx.remove(&HomeWriter::new(), &Key::new(worktree.as_str()));
}

pub fn replica(state: &State, worktree: &WorktreeId) -> Option<StoredReplicaSync> {
    (state.get::<ReplicaSyncKind>(&Key::new(worktree.as_str()))).cloned()
}

pub fn record_replica(tx: &Write<'_>, replica: StoredReplicaSync) {
    tx.put(&ReplicaSyncWriter::new(), replica);
}

#[cfg(test)]
mod tests;
