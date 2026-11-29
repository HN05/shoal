//! When each issue an `unowned_issue` trigger matches began to match while
//! unowned, and how long its last firing holds the next, in the store.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_forge_types::items::reference::ItemRef;
use shoal_store::Write;

use crate::time::UnixTime;

/// An issue the trigger matches while unowned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tracked {
    pub url: ItemRef,
    pub unowned_since: UnixTime,
    /// The trigger fires for it again no sooner than this.
    pub held_until: Option<UnixTime>,
}

/// Keep the clocks of the trigger `name` of `scope` for the issues it
/// matches while unowned now, `matched`: a new one's starts at `now`, and
/// one no longer among them goes, so it starts again once it is back.
/// Returns them all.
pub fn track(
    db: &Write<'_>,
    scope: &str,
    name: &str,
    matched: &HashSet<ItemRef>,
    now: UnixTime,
) -> Result<Vec<Tracked>> {
    for gone in tracked(db, scope, name)?
        .into_iter()
        .filter(|tracked| !matched.contains(&tracked.url))
    {
        db.execute(
            "DELETE FROM trigger_issues WHERE scope=?1 AND name=?2 AND url=?3",
            params![scope, name, gone.url],
        )?;
    }
    for url in matched {
        db.execute(
            "INSERT OR IGNORE INTO trigger_issues(scope,name,url,unowned_since)
                VALUES (?1,?2,?3,?4)",
            params![scope, name, url, now],
        )?;
    }
    tracked(db, scope, name)
}

/// The issues the trigger matched while unowned at its last pass.
pub fn tracked(db: &Connection, scope: &str, name: &str) -> Result<Vec<Tracked>> {
    Ok(db
        .prepare(
            "SELECT url,unowned_since,held_until FROM trigger_issues
                WHERE scope=?1 AND name=?2 ORDER BY unowned_since,url",
        )?
        .query_map(params![scope, name], |row| {
            Ok(Tracked {
                url: row.get(0)?,
                unowned_since: row.get(1)?,
                held_until: row.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// Hold the trigger's next firing for `url` until `until`.
pub fn hold(db: &Write<'_>, scope: &str, name: &str, url: &ItemRef, until: UnixTime) -> Result<()> {
    db.execute(
        "UPDATE trigger_issues SET held_until=?4 WHERE scope=?1 AND name=?2 AND url=?3",
        params![scope, name, url, until],
    )?;
    Ok(())
}
