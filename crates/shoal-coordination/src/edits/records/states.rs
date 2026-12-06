//! The state records of edits, keyed by space and number: what changed
//! about an edit since its entry recorded it. Most edits never have one.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{Connection, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    code::{CodeAt, CodeState},
    edits::EditAuthor,
};
use shoal_store::{Write, records::Json};

use super::index::Indexed;

shoal_store::stored_record! {
    /// What an edit's state record keeps beside its thread.
    pub(super) StateRecord(StoredState) in edit_states.record;
    schema = crate::SCHEMA;
    samples = tests::samples();
}

/// Who made an edit and where its lines are now, once a claim or a
/// following changed either.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredState {
    pub author: EditAuthor,
    pub latest: CodeAt,
    pub state: CodeState,
}

/// An edit's state record: the thread it is for now, and the rest.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Stated {
    pub thread: Option<i64>,
    pub state: StoredState,
}

/// The state records of the edits of the entry `indexed`, by number.
pub(super) fn of_entry(db: &Connection, indexed: &Indexed) -> Result<HashMap<u32, Stated>> {
    let mut statement = db.prepare_cached(
        "SELECT number,thread_id,record FROM edit_states
            WHERE space_id=?1 AND number BETWEEN ?2 AND ?3",
    )?;
    let found =
        statement.query_map(params![indexed.space, indexed.first, indexed.last], |row| {
            let stated = Stated {
                thread: row.get(1)?,
                state: row.get::<_, Json<StateRecord>>(2)?.into_inner(),
            };
            Ok((row.get(0)?, stated))
        })?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// The file versions where following took the edits of the space `space`.
pub(super) fn blobs_of_space(db: &Connection, space: &SpaceId) -> Result<Vec<String>> {
    let mut statement = db.prepare_cached("SELECT record FROM edit_states WHERE space_id=?1")?;
    let stored = statement.query_map([space], |row| row.get::<_, Json<StateRecord>>(0))?;
    let mut blobs = Vec::new();
    for stored in stored {
        blobs.extend(stored?.into_inner().latest.blob);
    }
    Ok(blobs)
}

/// Record `stated` as what changed about the edit `number` of the space
/// `space`.
pub(super) fn write(tx: &Write<'_>, space: &SpaceId, number: u32, stated: Stated) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO edit_states(space_id,number,thread_id,record) VALUES (?1,?2,?3,?4)
            ON CONFLICT(space_id,number) DO UPDATE SET thread_id=excluded.thread_id,
                record=excluded.record",
    )?
    .execute(params![
        space,
        number,
        stated.thread,
        Json::<StateRecord>::new(stated.state)
    ])?;
    Ok(())
}

/// Delete the state records of the edits of the entry `indexed`.
pub(super) fn delete_of(tx: &Write<'_>, indexed: &Indexed) -> Result<()> {
    tx.prepare_cached("DELETE FROM edit_states WHERE space_id=?1 AND number BETWEEN ?2 AND ?3")?
        .execute(params![indexed.space, indexed.first, indexed.last])?;
    Ok(())
}

#[cfg(test)]
mod tests;
