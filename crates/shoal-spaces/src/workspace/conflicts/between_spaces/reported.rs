//! What each pair's last check covered, kept for the workspace of this
//! machine it reports to.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};
use shoal_store::Write;
use shoal_store::records::Json;

shoal_store::stored_record! {
    /// What a pair's last check covered, beside the pair.
    CheckRecord(StoredCheck) in conflicts_between_spaces.record;
    schema = crate::SCHEMA;
    samples = tests::checks();
}

/// What a check's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredCheck {
    head: CommitId,
    other_head: CommitId,
    branch: BranchName,
    sensitive: String,
}

impl From<StoredCheck> for Check {
    fn from(stored: StoredCheck) -> Self {
        let StoredCheck {
            head,
            other_head,
            branch,
            sensitive,
        } = stored;
        Self {
            heads: (head, other_head),
            branch,
            sensitive,
        }
    }
}

impl From<&Check> for StoredCheck {
    fn from(check: &Check) -> Self {
        let Check {
            heads: (head, other_head),
            branch,
            sensitive,
        } = check.clone();
        Self {
            head,
            other_head,
            branch,
            sensitive,
        }
    }
}

/// What a pair's last check covered: this machine's workspace's head and
/// the other's, the branch the workspace's report went under, and the
/// digest of the sensitive patterns it checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Check {
    pub(super) heads: (CommitId, CommitId),
    pub(super) branch: BranchName,
    pub(super) sensitive: String,
}

/// The last check of each pair, by its workspace and the other.
pub(super) type Covered = HashMap<(SpaceId, SpaceId), Check>;

/// The last check of each recorded pair.
pub(super) fn covered(db: &Connection) -> Result<Covered> {
    let mut statement =
        db.prepare("SELECT workspace_id, other_id, record FROM conflicts_between_spaces")?;
    let rows = statement.query_map([], |row| {
        let check = row.get::<_, Json<CheckRecord>>(2)?.into_inner();
        Ok(((row.get(0)?, row.get(1)?), Check::from(check)))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Record `check` as the last check of the workspace `id`'s pair with
/// `other`. Does nothing once the workspace is gone.
pub(super) fn save(db: &Write<'_>, id: &SpaceId, other: &SpaceId, check: &Check) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO conflicts_between_spaces (workspace_id, other_id, record)
         SELECT ?1,?2,?3 WHERE EXISTS (SELECT 1 FROM workspaces WHERE id=?1)",
        params![
            id,
            other,
            Json::<CheckRecord>::new(StoredCheck::from(check))
        ],
    )?;
    Ok(())
}

/// Forget `pairs`, each by its workspace and the other.
pub(super) fn forget(db: &Write<'_>, pairs: &[(SpaceId, SpaceId)]) -> Result<()> {
    for (id, other) in pairs {
        db.execute(
            "DELETE FROM conflicts_between_spaces WHERE workspace_id=?1 AND other_id=?2",
            params![id, other],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
