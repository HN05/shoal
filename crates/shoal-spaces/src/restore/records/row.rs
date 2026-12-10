//! A removal record's row of `removed_spaces`: the columns that SQL keys,
//! checks or indexes, and the record that holds the rest of the removed
//! space.
use crate::forge::numbers::PullNumber;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::config::{modes::ModeName, permissions::PermissionsConfig};
use shoal_protocol::executions::{LastSession, StoppedAgent};
use shoal_protocol::model::{Base, Head, KeptLaunch, SpaceLinks, SpaceRef};
use shoal_protocol::priority::Priority;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::transcripts::SessionFile;
use shoal_store::records::Json;
use std::path::PathBuf;

use crate::model::{Checkpoint, EventCause, KeptWorktree, RemovedSpace};
use crate::time::UnixTime;
use crate::workspace::checkpoints::rows::StoredCheckpoint;

shoal_store::stored_record! {
    /// A removed space, as its removal record keeps it.
    pub(super) RemovalRecord(StoredRemoval) in removed_spaces.record;
    samples = tests::samples();
}

/// What a query selects to read a removal record, in the order of
/// [`Columns::values`].
pub(super) const COLUMNS: &str = "space_id,repository_id,expires_at,record";

/// The columns of a removal record's row.
pub(super) struct Columns {
    space_id: SpaceId,
    repository_id: Option<RepositoryId>,
    expires_at: UnixTime,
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
            mode,
            narrowing,
            priority,
            root_dir,
            worktree,
        } = removed.clone();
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
            mode,
            narrowing,
            priority,
            root_dir,
            worktree: worktree.map(|kept| Box::new(StoredWorktree::split(*kept))),
        };
        Self {
            space_id,
            repository_id,
            expires_at,
            record: Json::new(record),
        }
    }

    /// The values of [`COLUMNS`], in its order.
    pub(super) fn values(&self) -> [&dyn rusqlite::ToSql; 4] {
        [
            &self.space_id,
            &self.repository_id,
            &self.expires_at,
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
        mode,
        narrowing,
        priority,
        root_dir,
        worktree,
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
        mode,
        narrowing,
        priority,
        root_dir,
        worktree: worktree.map(|stored| Box::new(stored.kept())),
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
    launch: Option<KeptLaunch>,
    cause: EventCause,
    removed_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<ModeName>,
    #[serde(default, skip_serializing_if = "PermissionsConfig::is_empty")]
    narrowing: PermissionsConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    priority: Option<Priority>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    root_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    worktree: Option<Box<StoredWorktree>>,
}

/// What the record keeps of the space's worktree.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
struct StoredWorktree {
    /// The checkpoint taken at removal.
    checkpoint: StoredCheckpoint,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    base: Option<Base>,
    #[serde(flatten)]
    head: Head,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    builds_on: Option<PullNumber>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    setup_skipped: bool,
}

impl StoredWorktree {
    /// The record of `kept`.
    fn split(kept: KeptWorktree) -> Self {
        let KeptWorktree {
            checkpoint,
            base,
            head,
            builds_on,
            setup_skipped,
        } = kept;
        let checkpoint = StoredCheckpoint::from(checkpoint);
        Self {
            checkpoint,
            base,
            head,
            builds_on,
            setup_skipped,
        }
    }

    /// What this record keeps of the worktree.
    fn kept(self) -> KeptWorktree {
        let Self {
            checkpoint,
            base,
            head,
            builds_on,
            setup_skipped,
        } = self;
        let checkpoint = Checkpoint::from(checkpoint);
        KeptWorktree {
            checkpoint,
            base,
            head,
            builds_on,
            setup_skipped,
        }
    }
}

#[cfg(test)]
mod tests;
