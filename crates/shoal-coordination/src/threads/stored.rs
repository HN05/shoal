//! What a thread's state keeps in its record beside the columns its
//! constraints and indexes name.
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension as _};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::{space_names::SpaceName, threads::ThreadKind};
use shoal_store::records::Json;

use crate::time::UnixTime;

shoal_store::stored_record! {
    /// A thread's kind, name and opening time, with the names its parties
    /// had.
    pub ThreadRecord(StoredThread) in thread_states.record;
    schema = crate::SCHEMA;
    samples = tests::records();
}

/// What a thread's record holds. The names and numbers of its holder and
/// opener are those they had when they took their role, which name a space
/// this machine no longer has.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StoredThread {
    pub(super) kind: ThreadKind,
    pub(super) name: String,
    pub(super) created_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) holder_name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) holder_number: Option<SpaceNumber>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) opener_name: Option<SpaceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) opener_number: Option<SpaceNumber>,
    /// The space that resolved the thread, space 0 for the user, none
    /// while it is open and for Shoal's own resolutions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) resolver_id: Option<SpaceId>,
}

/// The record of the thread `id`.
pub(super) fn read(db: &Connection, id: i64) -> Result<StoredThread> {
    let record = db
        .query_row(
            "SELECT record FROM thread_states WHERE id=?1",
            [id],
            |row| row.get::<_, Json<ThreadRecord>>(0),
        )
        .optional()?
        .context("the thread was deleted meanwhile")?;
    Ok(record.into_inner())
}

#[cfg(test)]
mod tests;
