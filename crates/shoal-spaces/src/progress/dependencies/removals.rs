//! The dependencies Shoal wrote that no blocker ties any longer, queued in
//! the transaction that removed their blockers until the forge removes
//! them, so a crash between the two leaves none behind. A removal the forge
//! has started on is no blocker's to take over.
use std::collections::BTreeSet;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_store::Write;

use super::Pair;
use crate::progress::rows;

/// Where a queued removal stands as the forge is about to remove it.
#[derive(Debug, PartialEq, Eq)]
pub enum Start {
    /// Started: no blocker takes the dependency over until it is removed.
    Removing,
    /// A blocker ties the dependency again, which takes it over.
    Tied,
    /// It is no longer queued.
    Gone,
}

/// The queued removals the forge has not started on.
pub fn queued(db: &Connection) -> Result<BTreeSet<Pair>> {
    pairs(
        db,
        "SELECT issue,blocker FROM blocker_dependency_removals WHERE started=0",
    )
}

/// Every queued removal, started or not.
pub(super) fn all(db: &Connection) -> Result<BTreeSet<Pair>> {
    pairs(db, "SELECT issue,blocker FROM blocker_dependency_removals")
}

fn pairs(db: &Connection, sql: &str) -> Result<BTreeSet<Pair>> {
    Ok(db
        .prepare_cached(sql)?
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

/// Forget the removals of `pairs`, done or taken over.
pub fn forget(db: &Write<'_>, pairs: &BTreeSet<Pair>) -> Result<()> {
    let mut deleting =
        db.prepare_cached("DELETE FROM blocker_dependency_removals WHERE issue=?1 AND blocker=?2")?;
    for pair in pairs {
        deleting.execute(params![pair.issue, pair.blocker])?;
    }
    Ok(())
}

/// Start the removal of `pair` unless a blocker of any space ties it
/// again, which leaves it queued for that blocker to take over.
pub(super) fn start(db: &Write<'_>, pair: &Pair) -> Result<Start> {
    let queued: Option<i64> = db
        .query_row(
            "SELECT started FROM blocker_dependency_removals WHERE issue=?1 AND blocker=?2",
            params![pair.issue, pair.blocker],
            |row| row.get(0),
        )
        .optional()?;
    if queued.is_none() {
        return Ok(Start::Gone);
    }
    let tied = rows::tied_dependencies(db)?.contains(pair);
    db.execute(
        "UPDATE blocker_dependency_removals SET started=?3 WHERE issue=?1 AND blocker=?2",
        params![pair.issue, pair.blocker, !tied],
    )?;
    Ok(if tied { Start::Tied } else { Start::Removing })
}
