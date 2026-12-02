//! The dependencies Shoal wrote that no blocker ties any longer, queued in
//! the transaction that removed their blockers until the forge removes
//! them, so a crash between the two leaves none behind.
use std::collections::BTreeSet;

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_store::Write;

use super::Pair;

/// Every queued removal.
pub fn queued(db: &Connection) -> Result<BTreeSet<Pair>> {
    Ok(db
        .prepare_cached("SELECT issue,blocker FROM blocker_dependency_removals")?
        .query_map([], |row| {
            Ok(Pair {
                issue: row.get(0)?,
                blocker: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

pub fn queue(db: &Write<'_>, pairs: &BTreeSet<Pair>) -> Result<()> {
    let mut inserting = db.prepare_cached(
        "INSERT OR IGNORE INTO blocker_dependency_removals(issue,blocker) VALUES (?1,?2)",
    )?;
    for pair in pairs {
        inserting.execute(params![pair.issue, pair.blocker])?;
    }
    Ok(())
}

pub fn forget(db: &Write<'_>, pairs: &BTreeSet<Pair>) -> Result<()> {
    let mut deleting =
        db.prepare_cached("DELETE FROM blocker_dependency_removals WHERE issue=?1 AND blocker=?2")?;
    for pair in pairs {
        deleting.execute(params![pair.issue, pair.blocker])?;
    }
    Ok(())
}
