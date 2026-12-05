//! A removal record's row of `removed_spaces`: the columns that SQL keys,
//! checks or indexes, and the record that holds the rest of the removed
//! space.
use crate::forge::numbers::PullNumber;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    checkpoint_numbers::CheckpointNumber, repository_ids::RepositoryId, space_ids::SpaceId,
};
use shoal_protocol::config::{modes::ModeName, permissions::PermissionsConfig};
use shoal_protocol::executions::{LastSession, StoppedAgent};
use shoal_protocol::model::{Base, Head, QueuedStart, SpaceLinks, SpaceRef, WorkspaceRef};
use shoal_protocol::reviews::CarriedReview;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::transcripts::SessionFile;
use shoal_refs::BranchName;
use shoal_store::records::Json;
use std::path::PathBuf;

use crate::model::{EventCause, KeptChat, KeptWorkspace, RemovedKind, RemovedSpace};
use crate::time::UnixTime;
use crate::workspace::checkpoints::rows::{CheckpointKey, StoredCheckpoint};

shoal_store::stored_record! {
    /// A removed space, as its removal record keeps it.
    pub(super) RemovalRecord(StoredRemoval) in removed_spaces.record;
    samples = tests::samples();
}

/// What a query selects to read a removal record, in the order of
/// [`Columns::values`].
pub(super) const COLUMNS: &str = "space_id,repository_id,expires_at,chat,record";

/// The columns of a removal record's row.
pub(super) struct Columns {
    space_id: SpaceId,
    repository_id: Option<RepositoryId>,
    expires_at: UnixTime,
    chat: bool,
    record: Json<RemovalRecord>,
}

impl Columns {
    /// The columns that keep `removed`.
    pub(super) fn of(removed: &RemovedSpace) -> Self {
        let RemovedSpace {
            space_id,
            repository_id,
            name,
            parent,
            links,
            agents,
            last_sessions,
            session_files,
            launch,
            cause,
            removed_at,
            expires_at,
            kind,
        } = removed.clone();
        let kind = StoredKind::split(kind);
        let chat = matches!(kind, StoredKind::Chat { .. });
        let record = StoredRemoval {
            name,
            parent,
            links,
            agents,
            last_sessions,
            session_files,
            launch,
            cause,
            removed_at,
            kind,
        };
        Self {
            space_id,
            repository_id,
            expires_at,
            chat,
            record: Json::new(record),
        }
    }

    /// The values of [`COLUMNS`], in its order.
    pub(super) fn values(&self) -> [&dyn rusqlite::ToSql; 5] {
        [
            &self.space_id,
            &self.repository_id,
            &self.expires_at,
            &self.chat,
            &self.record,
        ]
    }
}

/// Reads the columns [`COLUMNS`] names.
pub(super) fn removed_space(row: &rusqlite::Row<'_>) -> rusqlite::Result<RemovedSpace> {
    let record: Json<RemovalRecord> = row.get("record")?;
    let StoredRemoval {
        name,
        parent,
        links,
        agents,
        last_sessions,
        session_files,
        launch,
        cause,
        removed_at,
        kind,
    } = record.into_inner();
    Ok(RemovedSpace {
        space_id: row.get("space_id")?,
        repository_id: row.get("repository_id")?,
        name,
        parent,
        links,
        agents,
        last_sessions,
        session_files,
        launch,
        cause,
        removed_at,
        expires_at: row.get("expires_at")?,
        kind: kind.removed_kind(),
    })
}

/// What a removal record holds: each field no column of its row holds.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredRemoval {
    name: SpaceName,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<SpaceRef>,
    links: SpaceLinks,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    agents: Vec<StoppedAgent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    last_sessions: Vec<LastSession>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    session_files: Vec<SessionFile>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    launch: Option<QueuedStart>,
    cause: EventCause,
    removed_at: UnixTime,
    #[serde(flatten)]
    kind: StoredKind,
}

/// What the record keeps of a space of one kind.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum StoredKind {
    Chat {
        chat: StoredChat,
    },
    /// Its fields sit beside the shared ones.
    Workspace(Box<StoredWorkspace>),
}

/// What the record keeps of a chat only.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct StoredChat {
    mode: ModeName,
    #[serde(default, skip_serializing_if = "PermissionsConfig::is_empty")]
    narrowing: PermissionsConfig,
    /// The workspace whose worktree it ran in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace: Option<RanIn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    root_dir: Option<PathBuf>,
}

/// The workspace a chat ran in, as it was named then.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct RanIn {
    id: SpaceId,
    name: SpaceName,
    branch: Option<BranchName>,
}

/// What the record keeps of a workspace only.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct StoredWorkspace {
    checkpoint: RemovalCheckpoint,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<Base>,
    #[serde(flatten)]
    head: Head,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    builds_on: Option<PullNumber>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    setup_skipped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_review: Option<CarriedReview>,
}

/// The checkpoint taken at removal.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct RemovalCheckpoint {
    workspace_id: SpaceId,
    repository_id: RepositoryId,
    number: CheckpointNumber,
    expires_at: UnixTime,
    #[serde(flatten)]
    record: StoredCheckpoint,
}

impl StoredKind {
    /// The record of `kind`.
    fn split(kind: RemovedKind) -> Self {
        match kind {
            RemovedKind::Chat { chat } => {
                let KeptChat {
                    mode,
                    narrowing,
                    workspace,
                    root_dir,
                } = *chat;
                let workspace =
                    workspace.map(|WorkspaceRef { id, name, branch }| RanIn { id, name, branch });
                let chat = StoredChat {
                    mode,
                    narrowing,
                    workspace,
                    root_dir,
                };
                Self::Chat { chat }
            }
            RemovedKind::Workspace(workspace) => {
                let KeptWorkspace {
                    checkpoint,
                    base,
                    head,
                    builds_on,
                    setup_skipped,
                    pending_review,
                } = *workspace;
                let (record, key) = StoredCheckpoint::split(&checkpoint);
                let checkpoint = RemovalCheckpoint {
                    workspace_id: key.workspace_id,
                    repository_id: key.repository_id,
                    number: key.number,
                    expires_at: key.expires_at,
                    record,
                };
                let workspace = StoredWorkspace {
                    checkpoint,
                    base,
                    head,
                    builds_on,
                    setup_skipped,
                    pending_review,
                };
                Self::Workspace(Box::new(workspace))
            }
        }
    }

    /// The kind this record keeps.
    fn removed_kind(self) -> RemovedKind {
        match self {
            Self::Chat { chat } => {
                let StoredChat {
                    mode,
                    narrowing,
                    workspace,
                    root_dir,
                } = chat;
                let workspace =
                    workspace.map(|RanIn { id, name, branch }| WorkspaceRef { id, name, branch });
                RemovedKind::Chat {
                    chat: Box::new(KeptChat {
                        mode,
                        narrowing,
                        workspace,
                        root_dir,
                    }),
                }
            }
            Self::Workspace(workspace) => {
                let StoredWorkspace {
                    checkpoint,
                    base,
                    head,
                    builds_on,
                    setup_skipped,
                    pending_review,
                } = *workspace;
                let RemovalCheckpoint {
                    workspace_id,
                    repository_id,
                    number,
                    expires_at,
                    record,
                } = checkpoint;
                let checkpoint = record.checkpoint(CheckpointKey {
                    workspace_id,
                    repository_id,
                    number,
                    expires_at,
                });
                RemovedKind::Workspace(Box::new(KeptWorkspace {
                    checkpoint,
                    base,
                    head,
                    builds_on,
                    setup_skipped,
                    pending_review,
                }))
            }
        }
    }
}

#[cfg(test)]
mod tests;
