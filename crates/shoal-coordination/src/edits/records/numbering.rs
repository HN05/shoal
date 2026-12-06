//! The numbering of each space's edits: a counter record per space of the
//! last number its edits took.
use anyhow::Result;
use rusqlite::{OptionalExtension as _, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Write, records::Json};

shoal_store::stored_record! {
    /// The last number a space's edits took.
    NumberingRecord(StoredNumbering) in space_change_numbers.record;
    schema = crate::SCHEMA;
    samples = vec![StoredNumbering { last: 12 }];
}

/// What a space's edit numbering keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
struct StoredNumbering {
    last: u32,
}

/// Take the next `count` numbers of the space `space`'s edits, which no
/// edit took; the first of them.
pub(super) fn reserve(tx: &Write<'_>, space: &SpaceId, count: u32) -> Result<u32> {
    let last = tx
        .query_row(
            "SELECT record FROM space_change_numbers WHERE space_id=?1",
            [space],
            |row| row.get::<_, Json<NumberingRecord>>(0),
        )
        .optional()?;
    let first = last.map_or(1, |last| last.into_inner().last + 1);
    let last = first + count - 1;
    tx.execute(
        "INSERT OR REPLACE INTO space_change_numbers(space_id,record) VALUES (?1,?2)",
        params![
            space,
            Json::<NumberingRecord>::new(StoredNumbering { last })
        ],
    )?;
    Ok(first)
}

/// Drop the numbering of the space `space`, once it has no edit left.
pub(super) fn forget(tx: &Write<'_>, space: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM space_change_numbers WHERE space_id=?1",
        [space],
    )?;
    Ok(())
}
