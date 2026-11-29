//! The heads of each pair's last check, kept for the workspace of this
//! machine it reports to.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_ids::space_ids::SpaceId;
use shoal_refs::CommitId;
use shoal_store::Write;

/// The heads of each pair's last check, by its workspace and the other.
pub(super) type Covered = HashMap<(SpaceId, SpaceId), (CommitId, CommitId)>;

/// The heads each recorded pair's last check covered, by this machine's
/// workspace and the other.
pub(super) fn covered(db: &Connection) -> Result<Covered> {
    let mut statement = db
        .prepare("SELECT workspace_id, other_id, head, other_head FROM conflicts_between_spaces")?;
    let rows = statement.query_map([], |row| {
        Ok(((row.get(0)?, row.get(1)?), (row.get(2)?, row.get(3)?)))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Record that the workspace `id`'s pair with `other` was checked at
/// `heads`, its own head and the other's. Does nothing once the workspace
/// is gone.
pub(super) fn save(
    db: &Write<'_>,
    id: &SpaceId,
    other: &SpaceId,
    heads: &(CommitId, CommitId),
) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO conflicts_between_spaces(workspace_id, other_id, head, other_head)
         SELECT ?1,?2,?3,?4 WHERE EXISTS (SELECT 1 FROM workspaces WHERE id=?1)",
        params![id, other, heads.0, heads.1],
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
