//! The rows of `space_holds`: the key and who placed each hold, which SQL
//! checks, and the record of the rest.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::records::Json;

use crate::model::{HoldPlacer, SpaceHold};
use crate::time::UnixTime;

shoal_store::stored_record! {
    /// What a hold keeps beside its space, name and placer.
    HoldRecord(StoredHold) in space_holds.record;
    schema = crate::SCHEMA;
    samples = tests::holds();
}

/// What a hold's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredHold {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    created_at: UnixTime,
}

/// Record the hold `name` on the space `id`, keeping a held name as it was
/// placed.
pub(super) fn insert(
    db: &Write<'_>,
    id: &SpaceId,
    name: &str,
    reason: Option<&str>,
    placed_by: HoldPlacer,
) -> Result<()> {
    let record = StoredHold {
        reason: reason.map(str::to_owned),
        created_at: UnixTime::now(),
    };
    db.execute(
        "INSERT INTO space_holds(space_id,name,placed_by,record) VALUES (?1,?2,?3,?4)
         ON CONFLICT(space_id,name) DO NOTHING",
        params![id, name, placed_by, Json::<HoldRecord>::new(record)],
    )?;
    Ok(())
}

/// Forget the hold `name` on the space `id`.
pub(super) fn delete(db: &Write<'_>, id: &SpaceId, name: &str) -> Result<()> {
    db.execute(
        "DELETE FROM space_holds WHERE space_id=?1 AND name=?2",
        params![id, name],
    )?;
    Ok(())
}

/// Who placed the hold `name` on the space `id`, none when it is not held.
pub(super) fn placed_by(db: &Connection, id: &SpaceId, name: &str) -> Result<Option<HoldPlacer>> {
    Ok(db
        .query_row(
            "SELECT placed_by FROM space_holds WHERE space_id=?1 AND name=?2",
            params![id, name],
            |row| row.get(0),
        )
        .optional()?)
}

const COLUMNS: &str = "SELECT space_id,name,placed_by,record FROM space_holds";

/// The hold `name` on the space `id`.
pub(super) fn hold(db: &Connection, id: &SpaceId, name: &str) -> Result<Option<SpaceHold>> {
    Ok(db
        .query_row(
            &format!("{COLUMNS} WHERE space_id=?1 AND name=?2"),
            params![id, name],
            row,
        )
        .optional()?)
}

/// The holds on the space `id`, by name.
pub(super) fn list(db: &Connection, id: &SpaceId) -> Result<Vec<SpaceHold>> {
    Ok(db
        .prepare_cached(&format!("{COLUMNS} WHERE space_id=?1 ORDER BY name"))?
        .query_map([id], row)?
        .collect::<rusqlite::Result<_>>()?)
}

fn row(row: &Row<'_>) -> rusqlite::Result<SpaceHold> {
    let StoredHold { reason, created_at } = row.get::<_, Json<HoldRecord>>("record")?.into_inner();
    Ok(SpaceHold {
        space_id: row.get("space_id")?,
        name: row.get("name")?,
        reason,
        created_at,
        placed_by: row.get("placed_by")?,
    })
}

#[cfg(test)]
mod tests;
