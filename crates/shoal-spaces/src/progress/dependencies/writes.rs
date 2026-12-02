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

/// Of `pairs`, whose blockers went before their writes were answered,
/// those Shoal asked the forge for, which may have written them; their
/// attempts are forgotten, for the caller to queue their removal.
pub fn abandon(db: &Write<'_>, pairs: &BTreeSet<Pair>) -> Result<BTreeSet<Pair>> {
    let mut asked = BTreeSet::new();
    for pair in pairs {
        if attempted(db, pair)? {
            asked.insert(pair.clone());
        }
    }
    forget(db, &asked)?;
    Ok(asked)
}

/// Forget the attempts no blocker of any space waits for any longer, as a
/// blocker that went before its attempt was recorded leaves, and queue the
/// removal of what they may have written.
pub(super) fn abandon_orphans(db: &Write<'_>) -> Result<BTreeSet<Pair>> {
    let attempts: BTreeSet<Pair> = db
        .prepare_cached("SELECT issue,blocker FROM blocker_dependency_writes")?
        .query_map([], |row| {
            Ok(Pair {
                issue: row.get(0)?,
                blocker: row.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let orphans = &attempts - &rows::waiting_dependencies(db)?;
    forget(db, &orphans)?;
    super::removals::queue(db, &orphans)?;
    Ok(orphans)
}
