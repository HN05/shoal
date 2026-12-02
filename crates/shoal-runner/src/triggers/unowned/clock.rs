//! When each issue an `unowned_issue` trigger matches began to match while
//! unowned, and how long its last firing holds the next, in the store.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_forge_types::items::reference::ItemRef;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// An issue's clocks, beside its trigger and its URL.
    ClockRecord(StoredClock) in trigger_issues.record;
    schema = crate::SCHEMA;
    samples = tests::clocks();
}

#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredClock {
    unowned_since: UnixTime,
    held_until: Option<UnixTime>,
}

/// What a pass changes of a trigger's clocks: the issues it no longer
/// matches, whose clocks go, and those it matches anew, whose clocks start.
struct Changes<'a> {
    gone: Vec<&'a ItemRef>,
    new: Vec<&'a ItemRef>,
}

/// The changes to the clocks `tracked` once the trigger matches `matched`.
fn changes<'a>(tracked: &'a [Tracked], matched: &'a HashSet<ItemRef>) -> Changes<'a> {
    let gone = (tracked.iter())
        .map(|tracked| &tracked.url)
        .filter(|url| !matched.contains(*url))
        .collect();
    let new = (matched.iter())
        .filter(|url| !tracked.iter().any(|tracked| tracked.url == **url))
        .collect();
    Changes { gone, new }
}

/// Order `tracked` longest unowned first, then by URL.
fn in_order(tracked: &mut [Tracked]) {
    tracked.sort_by(|a, b| {
        (a.unowned_since.cmp(&b.unowned_since)).then_with(|| a.url.url().cmp(b.url.url()))
    });
}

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
    let kept = tracked(db, scope, name)?;
    let Changes { gone, new } = changes(&kept, matched);
    for url in gone {
        db.execute(
            "DELETE FROM trigger_issues WHERE scope=?1 AND name=?2 AND url=?3",
            params![scope, name, url],
        )?;
    }
    let record = Json::<ClockRecord>::new(StoredClock {
        unowned_since: now,
        held_until: None,
    });
    for url in new {
        db.execute(
            "INSERT OR IGNORE INTO trigger_issues(scope,name,url,record) VALUES (?1,?2,?3,?4)",
            params![scope, name, url, record],
        )?;
    }
    tracked(db, scope, name)
}

/// The issues the trigger matched while unowned at its last pass, longest
/// unowned first.
pub fn tracked(db: &Connection, scope: &str, name: &str) -> Result<Vec<Tracked>> {
    let mut tracked = db
        .prepare("SELECT url,record FROM trigger_issues WHERE scope=?1 AND name=?2")?
        .query_map(params![scope, name], |row| {
            let stored = row.get::<_, Json<ClockRecord>>(1)?.into_inner();
            Ok(Tracked {
                url: row.get(0)?,
                unowned_since: stored.unowned_since,
                held_until: stored.held_until,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    in_order(&mut tracked);
    Ok(tracked)
}

/// Forget the clocks of the trigger `name` of `scope`, so each issue's
/// starts again.
pub fn forget(db: &Write<'_>, scope: &str, name: &str) -> Result<()> {
    db.execute(
        "DELETE FROM trigger_issues WHERE scope=?1 AND name=?2",
        params![scope, name],
    )?;
    Ok(())
}

/// Hold the trigger's next firing for `url` until `until`.
pub fn hold(db: &Write<'_>, scope: &str, name: &str, url: &ItemRef, until: UnixTime) -> Result<()> {
    let stored = db
        .query_row(
            "SELECT record FROM trigger_issues WHERE scope=?1 AND name=?2 AND url=?3",
            params![scope, name, url],
            |row| row.get::<_, Json<ClockRecord>>(0),
        )
        .optional()?;
    let Some(stored) = stored else {
        return Ok(());
    };
    let record = Json::<ClockRecord>::new(StoredClock {
        held_until: Some(until),
        ..stored.into_inner()
    });
    db.execute(
        "UPDATE trigger_issues SET record=?4 WHERE scope=?1 AND name=?2 AND url=?3",
        params![scope, name, url, record],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests;
