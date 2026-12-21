use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::Connection;

pub(crate) type Recorded = BTreeMap<String, i64>;

/// None when it lacks the table, as a database a release before the floor
/// wrote does.
pub(crate) fn recorded(db: &Connection) -> Result<Recorded> {
    let table = "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='schema_versions'";
    if !crate::exists(db, table, [])? {
        return Ok(Recorded::new());
    }
    let mut statement = db.prepare("SELECT name,version FROM schema_versions")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn record(db: &Connection, name: &str, version: i64) -> Result<()> {
    db.execute(
        "INSERT INTO schema_versions(name,version) VALUES (?1,?2)
            ON CONFLICT(name) DO UPDATE SET version=excluded.version",
        (name, version),
    )?;
    Ok(())
}
