//! The preparation of links migration 4. A source's reported failure stands
//! while the source keeps failing with its error, so each report names that
//! error. Earlier releases dropped it once the source was read, and such a
//! report goes, as one whose source has recovered.
use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde_json::{Map, Value};

/// The tables that hold what a space's watch or poll last saw of an item.
const ACTIVITY_TABLES: &[&str] = &["pr_activity", "space_item_activity"];

pub(super) fn drop_unnamed(db: &Connection) -> Result<()> {
    for table in ACTIVITY_TABLES {
        for (rowid, text) in rows(db, table)? {
            let mut record = serde_json::from_str::<Map<String, Value>>(&text)
                .with_context(|| format!("{table} row {rowid}: the record is no JSON object"))?;
            if drop_reports_without_error(&mut record) {
                db.execute(
                    &format!("UPDATE {table} SET record=?2 WHERE rowid=?1"),
                    params![rowid, Value::Object(record).to_string()],
                )?;
            }
        }
    }
    Ok(())
}

/// Drop each report of `record` that names no error, returning whether one
/// went.
fn drop_reports_without_error(record: &mut Map<String, Value>) -> bool {
    let Some(Value::Object(reported)) = record.get_mut("reported") else {
        return false;
    };
    let before = reported.len();
    reported.retain(|_, failure| failure.get("error").is_some_and(Value::is_string));
    reported.len() != before
}

/// The rowid and record of each row of `table`.
fn rows(db: &Connection, table: &str) -> Result<Vec<(i64, String)>> {
    Ok(db
        .prepare(&format!("SELECT rowid,record FROM {table}"))?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}
