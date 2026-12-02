//! The dependencies Shoal is writing, recorded before it asks the forge,
//! so a write the forge took before a crash counts as Shoal's when the
//! retry finds it there.

use std::collections::BTreeSet;

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_store::Write;

use super::Pair;
use crate::progress::rows;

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

/// The attempts no blocker of any space waits for any longer, as a
/// blocker that went while its dependency was written leaves.
pub(super) fn orphans(db: &Connection) -> Result<BTreeSet<Pair>> {
    let attempts: BTreeSet<Pair> = db
        .prepare_cached("SELECT issue,blocker FROM blocker_dependency_writes")?
        .query_map([], |row| Ok(Pair::read(row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(&attempts - &rows::waiting_dependencies(db)?)
}

/// Forget the attempt at `pair` while it is still an orphan and queue the
/// removal of what it may have written: Shoal asked the forge for it and
/// never heard back. The caller claims the issue's dependencies, so no
/// write that would answer it is under way.
pub(super) fn abandon_orphan(db: &Write<'_>, pair: &Pair) -> Result<()> {
    if !orphans(db)?.contains(pair) {
        return Ok(());
    }
    let abandoned = BTreeSet::from([pair.clone()]);
    forget(db, &abandoned)?;
    super::removals::queue(db, &abandoned)
}
