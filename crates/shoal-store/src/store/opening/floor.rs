use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use rusqlite::Connection;

use crate::schema::{FLOOR_RELEASE, Schema};

// A crash can leave the schema versions ahead of the record edits. Once
// SQL advances again, the release that can finish those edits cannot open it.
pub(super) fn check(db: &Connection, schemas: &[&Schema]) -> Result<()> {
    let Some(versions) = snapshot_versions(db)? else {
        return Ok(());
    };
    let supported = if versions.is_empty() {
        !has_state_entries(db)?
    } else {
        meets_floors(&versions, schemas)
    };
    ensure!(
        supported,
        "the stored records need an upgrade through Shoal {FLOOR_RELEASE}; \
         start that release once, or restart the later release that began the upgrade"
    );
    Ok(())
}

fn meets_floors(versions: &BTreeMap<String, i64>, schemas: &[&Schema]) -> bool {
    schemas.iter().all(|schema| {
        schema.kinds.iter().all(|kind| {
            versions
                .get(kind.name())
                .is_none_or(|version| *version >= schema.floor)
        })
    })
}

fn has_state_entries(db: &Connection) -> Result<bool> {
    crate::exists(db, "SELECT 1 FROM log WHERE class='state'", [])
}

fn snapshot_versions(db: &Connection) -> Result<Option<BTreeMap<String, i64>>> {
    let table = "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='snapshots'";
    if !crate::exists(db, table, [])? {
        return Ok(None);
    }
    let mut statement = db.prepare(
        "SELECT kind,version FROM snapshots
         WHERE sequence=(SELECT max(sequence) FROM snapshots) AND part=0",
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(Some(rows.collect::<rusqlite::Result<_>>()?))
}
