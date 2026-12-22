//! Changes of protocol records: what a daemon's view broadcasts and what a
//! [`Replica`](super::replica::Replica) applies.
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};

use super::records::{Record, RecordKey};
use crate::change_log::Sequence;

/// A record with the spaces it belongs to, which decide who sees it. A
/// record that belongs to no space, such as a repository or the user's
/// alert, belongs to the machine.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Member {
    pub record: Record,
    pub spaces: Vec<SpaceId>,
}

/// A change of one record: its whole new value, or its removal.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Put(Box<Member>),
    Remove(RecordKey),
}

impl Change {
    pub fn key(&self) -> RecordKey {
        match self {
            Self::Put(member) => member.record.key(),
            Self::Remove(key) => key.clone(),
        }
    }
}

/// One batch of changes to a machine's records, as a log such as its
/// view's numbers them.
#[derive(Debug, Clone)]
pub struct Changes {
    /// The machine whose records they change; none for a machine in no hub.
    pub machine: Option<MemberId>,
    /// The number the log gave the batch.
    pub sequence: Sequence,
    pub changes: Vec<Change>,
}

/// What a stored change affects among the protocol records, which a
/// daemon's view derives again. Each stored record kind says what its
/// changes affect.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Affected {
    Repository(shoal_ids::repository_ids::RepositoryId),
    /// The space's record, its reported sessions and its links.
    Space(SpaceId),
    /// Every record that belongs to the space, as a change of its name or
    /// its number shows in each.
    Members(SpaceId),
    /// The records of each space that works in the worktree or may.
    Worktree(shoal_ids::worktree_ids::WorktreeId),
    /// The records that send the attached file kept at the path.
    File(std::path::PathBuf),
    /// The thread with the record ID.
    Thread(i64),
    /// The approval request stored under the key.
    Approval(String),
    /// The alert with the ID.
    Alert(i64),
}
