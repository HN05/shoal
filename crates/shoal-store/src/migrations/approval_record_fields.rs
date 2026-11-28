//! The preparation of migration 342. It drops the fields of each approval
//! request's record that Shoal no longer writes there, such as the `id`
//! that records older than migration 320 held and that migration left.
use anyhow::Result;
use rusqlite::{Connection, params};
use serde_json::Value;

/// The fields of a record when this migration was written.
const FIELDS: &[&str] = &[
    "space",
    "specification",
    "lifetime",
    "reason",
    "created_at",
    "decided_at",
    "routed",
    "url",
    "warnings",
    "gate",
];

pub(super) fn drop_unwritten_fields(db: &Connection) -> Result<()> {
    for (rowid, record) in records(db)? {
        // A record that is no JSON object stays as it is, for reads to leave
        // out: failing here would stop the daemon over one request.
        let Ok(Value::Object(mut fields)) = serde_json::from_str(&record) else {
            continue;
        };
        let held = fields.len();
        fields.retain(|name, _| FIELDS.contains(&name.as_str()));
        if fields.len() < held {
            db.execute(
                "UPDATE access_requests SET record=?2 WHERE rowid=?1",
                params![rowid, Value::Object(fields).to_string()],
            )?;
        }
    }
    Ok(())
}

/// The row ID and record of every request.
fn records(db: &Connection) -> Result<Vec<(i64, String)>> {
    let mut reading = db.prepare("SELECT rowid,record FROM access_requests")?;
    let rows = reading.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
