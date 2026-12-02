//! The dependencies Shoal is writing, recorded before it asks the forge,
//! so a write the forge took before a crash counts as Shoal's when the
//! retry finds it there.

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_store::Write;

use super::Pair;

/// Whether Shoal asked the forge to write `pair` without recording its
/// answer.
pub(super) fn attempted(db: &Connection, pair: &Pair) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM blocker_dependency_writes WHERE issue=?1 AND blocker=?2)",
        params![pair.issue, pair.blocker],
        |row| row.get(0),
    )?)
}

pub(super) fn attempt(db: &Write<'_>, pair: &Pair) -> Result<()> {
    db.execute(
        "INSERT OR IGNORE INTO blocker_dependency_writes(issue,blocker) VALUES (?1,?2)",
        params![pair.issue, pair.blocker],
    )?;
    Ok(())
}

/// Forget the attempts at `pairs`, whose answers are recorded.
pub(super) fn forget<'a>(db: &Write<'_>, pairs: impl IntoIterator<Item = &'a Pair>) -> Result<()> {
    let mut deleting =
        db.prepare_cached("DELETE FROM blocker_dependency_writes WHERE issue=?1 AND blocker=?2")?;
    for pair in pairs {
        deleting.execute(params![pair.issue, pair.blocker])?;
    }
    Ok(())
}
