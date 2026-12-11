//! The record of each space's row: its name, mode and creation time, which
//! the journal and most subsystems read. `shoal-spaces` writes it.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::config::modes::ModeName;
use shoal_protocol::space_names::SpaceName;
use shoal_protocol::time::UnixTime;

use crate::records::Json;

crate::stored_record! {
    /// What a space's row keeps beside its keys and where it runs.
    pub SpaceRecord(StoredSpace) in spaces.record;
    samples = tests::spaces();
}

/// What a space's record holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoredSpace {
    pub name: SpaceName,
    /// The mode its agents run in; none for a space without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<ModeName>,
    pub created_at: UnixTime,
    /// Whether lists leave it out, as the daemon records space 0 and a
    /// task's space.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// The record a query selected as `column`.
pub fn stored(row: &Row<'_>, column: &str) -> rusqlite::Result<StoredSpace> {
    Ok(row.get::<_, Json<SpaceRecord>>(column)?.into_inner())
}

/// The name of the space whose record a query selected as `column`.
pub fn name(row: &Row<'_>, column: &str) -> rusqlite::Result<SpaceName> {
    Ok(stored(row, column)?.name)
}

/// The name of the space whose record a query selected as `column`, none
/// where an outer join found no space.
pub fn name_if_any(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<SpaceName>> {
    let record = row.get::<_, Option<Json<SpaceRecord>>>(column)?;
    Ok(record.map(|record| record.into_inner().name))
}

/// The record of the space `id`; none for no space.
pub fn of(db: &crate::Read<'_>, id: &SpaceId) -> Result<Option<StoredSpace>> {
    Ok(db
        .query_row("SELECT record FROM spaces WHERE id=?1", [id], |row| {
            stored(row, "record")
        })
        .optional()?)
}

/// The name of the space `id`; none for no space.
pub fn name_of(db: &crate::Read<'_>, id: &SpaceId) -> Result<Option<SpaceName>> {
    Ok(of(db, id)?.map(|stored| stored.name))
}

/// The number of the space `id`; none for no space.
pub fn number_of(db: &Connection, id: &SpaceId) -> Result<Option<SpaceNumber>> {
    Ok(db
        .query_row("SELECT number FROM spaces WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?)
}

#[cfg(test)]
mod tests;
