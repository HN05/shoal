//! How the store keeps a shared item: its key as text and its value as
//! JSON, none for a removed item.
use anyhow::Result;
use rusqlite::Row;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_store::records::Json;

use shoal_protocol::hub::sharing;

use super::{Copy, Kind};

shoal_store::stored_record! {
    /// A shared item's value, as the hub's copies and a machine's agreed
    /// copies keep it.
    pub SharedValueRecord(SharedValue) in hub_shared_items.value, shared_items.value;
    schema = crate::SCHEMA;
    samples = tests::values();
}

/// A shared item's value, in the shape of its kind.
#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum SharedValue {
    /// A shared file's or local config's text.
    Text(String),
    /// A shared repository.
    Repository { url: String, name: String },
}

/// The key, value and revision columns of a row.
pub(super) type Columns = (String, Option<Json<SharedValueRecord>>, i64);

pub(super) fn row(row: &Row<'_>) -> rusqlite::Result<Columns> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
}

/// The copy of `S` the `columns` of a row hold.
pub(super) fn copy<S: Kind>((key, value, revision): Columns) -> Result<Copy<S>> {
    Ok(sharing::Copy {
        key: key.parse()?,
        value: decode::<S>(value)?,
        revision,
    })
}

pub(super) fn encode<S: Kind>(value: Option<&S::Value>) -> Option<Json<SharedValueRecord>> {
    value.map(|value| Json::new(S::stored(value)))
}

pub(super) fn decode<S: Kind>(value: Option<Json<SharedValueRecord>>) -> Result<Option<S::Value>> {
    value
        .map(|value| S::from_stored(value.into_inner()))
        .transpose()
}

#[cfg(test)]
mod tests;
