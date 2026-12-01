//! The `schema_versions` table, the store's own, which records the version
//! of each schema a database holds.
use std::collections::BTreeMap;

use anyhow::Result;
use rusqlite::Connection;

/// The table, made with the version it first records, so a migration that
/// fails takes it back with the rest of its transaction. A new database
/// takes it with core's generated schema.
const TABLE: &str = "CREATE TABLE schema_versions (
    name TEXT PRIMARY KEY,
    version INTEGER NOT NULL
)";

/// Each schema's version, by its name.
pub(crate) type Recorded = BTreeMap<String, i64>;

/// The versions `db` records. A database without the table, as
/// [`FLOOR_RELEASE`](super::FLOOR_RELEASE) wrote, records core's alone, as
/// `PRAGMA user_version`.
pub(crate) fn recorded(db: &Connection) -> Result<Recorded> {
    if !has_table(db)? {
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let core = (version != 0).then(|| (crate::CORE.name.to_owned(), version));
        return Ok(core.into_iter().collect());
    }
    let mut statement = db.prepare("SELECT name,version FROM schema_versions")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Record that `db` holds `version` of the schema `name`. The write that
/// makes the table moves core's version out of `PRAGMA user_version` into it
/// first, whichever schema it records.
pub(crate) fn record(db: &Connection, name: &str, version: i64) -> Result<()> {
    if !has_table(db)? {
        let core: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        db.execute_batch(TABLE)?;
        if core != 0 {
            upsert(db, crate::CORE.name, core)?;
        }
        db.pragma_update(None, "user_version", 0)?;
    }
    upsert(db, name, version)
}

/// Whether `db` has the table of versions.
fn has_table(db: &Connection) -> Result<bool> {
    let table = "SELECT 1 FROM sqlite_schema WHERE type='table' AND name='schema_versions'";
    crate::exists(db, table, [])
}

fn upsert(db: &Connection, name: &str, version: i64) -> Result<()> {
    db.execute(
        "INSERT INTO schema_versions(name,version) VALUES (?1,?2)
            ON CONFLICT(name) DO UPDATE SET version=excluded.version",
        (name, version),
    )?;
    Ok(())
}
