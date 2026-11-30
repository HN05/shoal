//! What each pair's last check covered, kept for the workspace of this
//! machine it reports to.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::{BranchName, CommitId};
use shoal_store::Write;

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
    let mut statement = db.prepare(
        "SELECT workspace_id, other_id, head, other_head, branch, sensitive
         FROM conflicts_between_spaces",
    )?;
    let rows = statement.query_map([], |row| {
        let check = Check {
            heads: (row.get(2)?, row.get(3)?),
            branch: row.get(4)?,
            sensitive: row.get(5)?,
        };
        Ok(((row.get(0)?, row.get(1)?), check))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Record `check` as the last check of the workspace `id`'s pair with
/// `other`. Does nothing once the workspace is gone.
pub(super) fn save(db: &Write<'_>, id: &SpaceId, other: &SpaceId, check: &Check) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO conflicts_between_spaces
            (workspace_id, other_id, head, other_head, branch, sensitive)
         SELECT ?1,?2,?3,?4,?5,?6 WHERE EXISTS (SELECT 1 FROM workspaces WHERE id=?1)",
        params![
            id,
            other,
            check.heads.0,
            check.heads.1,
            check.branch,
            check.sensitive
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
