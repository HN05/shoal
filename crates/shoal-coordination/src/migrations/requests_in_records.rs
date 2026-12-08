use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _};
use serde_json::{Value, json};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Key, kind_ids};

use super::moved::{self, put, record};

/// Append a record for each request core's table keeps, in the order the
/// requests were made, with the sequence that orders the next ones. Core
/// migrates first and keeps the table, unread, until the floor passes this
/// migration.
pub(super) fn move_into_records(db: &Connection) -> Result<()> {
    let sql = "SELECT id,space_id,proposer_id,repository_id,target_key,name,status,decider,
            active,space_number,number,rowid,record
        FROM access_requests";
    moved::each(db, "access_requests", sql, |row| {
        let key: String = row.get(0)?;
        let mut fields = record(row, 12)?;
        for (name, at) in [
            ("key", 0),
            ("space_id", 1),
            ("proposer_id", 2),
            ("repository_id", 3),
            ("target", 4),
            ("name", 5),
            ("status", 6),
            ("decider", 7),
            ("order", 11),
        ] {
            put(&mut fields, name, row, at)?;
        }
        if row.get::<_, bool>(8)? {
            fields.insert("active".into(), Value::Bool(true));
        }
        let (space, item): (u32, u32) = (row.get(9)?, row.get(10)?);
        let number =
            json!({"space_number": space, "item": item, "number": format!("{space}.{item}")});
        fields.insert("number".into(), number);
        // The record leaves out what holds no value.
        fields.retain(|_, value| !value.is_null() && *value != Value::Bool(false));
        let owner: Option<String> = row.get(1)?;
        let proposer: Option<String> = row.get(2)?;
        let space = owner.or(proposer).map(SpaceId::from);
        Ok((Key::new(key), space, fields))
    })?;
    move_sequence(db)
}

/// The sequence that orders requests, from the last row core's table took.
fn move_sequence(db: &Connection) -> Result<()> {
    let last: Option<i64> = db
        .query_row("SELECT MAX(rowid) FROM access_requests", [], |row| {
            row.get(0)
        })
        .optional()?
        .flatten();
    let Some(last) = last else {
        return Ok(());
    };
    kind_ids::moved(db, "access_requests", last)
}
