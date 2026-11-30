//! A removal record's row of `removed_spaces`: the columns that queries read
//! and restores change, and the record that holds the rest of the removed
//! space.
use crate::forge::numbers::PullNumber;
use anyhow::{Context as _, Result, bail};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{
    checkpoint_numbers::CheckpointNumber, repository_ids::RepositoryId, space_ids::SpaceId,
};
use shoal_protocol::config::{modes::ModeName, permissions::PermissionsConfig};
use shoal_protocol::executions::{LastSession, StoppedAgent};
use shoal_protocol::model::{Base, Head, SpaceLinks, SpaceRef, WorkspaceRef};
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
pub(super) const COLUMNS: &str =
    "space_id,repository_id,name,expires_at,chat_workspace_id,checkpoint_expires_at,chat,record";

/// The columns of a removal record's row.
pub(super) struct Columns {
    space_id: SpaceId,
    repository_id: Option<RepositoryId>,
    name: SpaceName,
    expires_at: UnixTime,
    /// The workspace a chat ran in.
    chat_workspace_id: Option<SpaceId>,
    /// When a workspace's removal checkpoint expires.
    checkpoint_expires_at: Option<UnixTime>,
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
            cause,
            removed_at,
            expires_at,
            kind,
        } = removed.clone();
        let (kind, chat_workspace_id, checkpoint_expires_at) = StoredKind::split(kind);
        let chat = matches!(kind, StoredKind::Chat { .. });
        let record = StoredRemoval {
            parent,
            links,
            agents,
            last_sessions,
            session_files,
            cause,
            removed_at,
            kind,
        };
        Self {
            space_id,
            repository_id,
            name,
            expires_at,
            chat_workspace_id,
            checkpoint_expires_at,
            chat,
            record: Json::new(record),
        }
    }

    /// The values of [`COLUMNS`], in its order.
    pub(super) fn values(&self) -> [&dyn rusqlite::ToSql; 8] {
        [
            &self.space_id,
            &self.repository_id,
            &self.name,
            &self.expires_at,
            &self.chat_workspace_id,
            &self.checkpoint_expires_at,
            &self.chat,
            &self.record,
        ]
    }
}

/// Reads the columns [`COLUMNS`] names.
pub(super) fn removed_space(row: &rusqlite::Row<'_>) -> rusqlite::Result<RemovedSpace> {
    let record: Json<RemovalRecord> = row.get("record")?;
    let StoredRemoval {
        parent,
        links,
        agents,
        last_sessions,
        session_files,
        cause,
        removed_at,
        kind,
    } = record.into_inner();
    let space_id: SpaceId = row.get("space_id")?;
    let ran_in = row.get("chat_workspace_id")?;
    let checkpoint_expires_at = row.get("checkpoint_expires_at")?;
    let kind = (kind.removed_kind(ran_in, checkpoint_expires_at))
        .with_context(|| format!("the removal record of {space_id}"))
        .map_err(|error| {
            rusqlite::Error::FromSqlConversionFailure(7, rusqlite::types::Type::Text, error.into())
        })?;
    Ok(RemovedSpace {
        space_id,
        repository_id: row.get("repository_id")?,
        name: row.get("name")?,
        parent,
        links,
        agents,
        last_sessions,
        session_files,
        cause,
        removed_at,
        expires_at: row.get("expires_at")?,
        kind,
    })
}

/// What a removal record holds: each field no column of its row holds.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredRemoval {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parent: Option<SpaceRef>,
    links: SpaceLinks,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    agents: Vec<StoppedAgent>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    last_sessions: Vec<LastSession>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    session_files: Vec<SessionFile>,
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
    /// The workspace whose worktree it ran in, whose ID a column holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    workspace: Option<RanIn>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    root_dir: Option<PathBuf>,
}

/// The workspace a chat ran in, as it was named then.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct RanIn {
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

/// The checkpoint taken at removal, whose expiry a column holds.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct RemovalCheckpoint {
    workspace_id: SpaceId,
    repository_id: RepositoryId,
    number: CheckpointNumber,
    #[serde(flatten)]
    record: StoredCheckpoint,
}

impl StoredKind {
    /// The record of `kind`, the workspace a chat ran in and when a
    /// workspace's checkpoint expires, which columns hold.
    fn split(kind: RemovedKind) -> (Self, Option<SpaceId>, Option<UnixTime>) {
        match kind {
            RemovedKind::Chat { chat } => {
                let KeptChat {
                    mode,
                    narrowing,
                    workspace,
                    root_dir,
                } = *chat;
                let (ran_in, workspace) = match workspace {
                    Some(WorkspaceRef { id, name, branch }) => {
                        (Some(id), Some(RanIn { name, branch }))
                    }
                    None => (None, None),
                };
                let chat = StoredChat {
                    mode,
                    narrowing,
                    workspace,
                    root_dir,
                };
                (Self::Chat { chat }, ran_in, None)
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
                (
                    Self::Workspace(Box::new(workspace)),
                    None,
                    Some(key.expires_at),
                )
            }
        }
    }

    /// The kind this record keeps, with the workspace a chat ran in and
    /// when a workspace's checkpoint expires.
    fn removed_kind(
        self,
        ran_in: Option<SpaceId>,
        checkpoint_expires_at: Option<UnixTime>,
    ) -> Result<RemovedKind> {
        Ok(match self {
            Self::Chat { chat } => {
                let StoredChat {
                    mode,
                    narrowing,
                    workspace,
                    root_dir,
                } = chat;
                let workspace = match (ran_in, workspace) {
                    (Some(id), Some(RanIn { name, branch })) => {
                        Some(WorkspaceRef { id, name, branch })
                    }
                    (None, None) => None,
                    (Some(_), None) => bail!("it names no workspace the chat ran in"),
                    (None, Some(_)) => bail!("the workspace the chat ran in has no ID"),
                };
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
                    record,
                } = checkpoint;
                let expires_at = checkpoint_expires_at.context("its checkpoint has no expiry")?;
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
        })
    }
}

#[cfg(test)]
mod tests;
