//! The store's change log as the daemon reads it out: its entries, each a
//! header and a decoded body. `docs/design/daemon.md`, under Change log,
//! says what the log keeps.
use std::{fmt, str::FromStr};

use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_states::states;

use crate::{space_names::SpaceSelector, time::UnixTime};

states!(
    /// What an entry of the log records.
    EntryClass: ValueEnum {
        /// A put of a record's whole new value, or a remove of its key.
        State => "state",
        /// A journal event, which changes no live state.
        Journal => "journal",
        /// An agent's edit, which changes no live state.
        Edit => "edit",
    }
);

/// An entry's place in the log, which every entry shares and which only
/// grows, so a reader resumes after the last one it read.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(transparent)]
pub struct Sequence(i64);

impl Sequence {
    /// Before every entry: a read after it starts at the first.
    pub const START: Self = Self(0);

    pub const fn new(sequence: i64) -> Self {
        Self(sequence)
    }

    pub const fn get(self) -> i64 {
        self.0
    }
}

impl fmt::Display for Sequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A nonnegative sequence number, as the command line passes one.
impl FromStr for Sequence {
    type Err = anyhow::Error;

    fn from_str(text: &str) -> Result<Self> {
        let sequence: i64 = (text.parse()).context("a sequence number is a whole number")?;
        anyhow::ensure!(sequence >= 0, "a sequence number is nonnegative");
        Ok(Self(sequence))
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::ToSql for Sequence {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        self.0.to_sql()
    }
}

#[cfg(feature = "rusqlite")]
impl rusqlite::types::FromSql for Sequence {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        i64::column_result(value).map(Self)
    }
}

/// Which entries a read returns: the first `limit` after `after`, of the
/// space and class it names, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EntryQuery {
    pub after: Sequence,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceSelector>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<EntryClass>,
    pub limit: u32,
}

/// One entry of the log: its header, then its body decoded from
/// MessagePack. A remove has no body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Entry {
    pub sequence: Sequence,
    pub at: UnixTime,
    pub class: EntryClass,
    /// The record kind a state entry changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The key of the record a state entry changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<SpaceId>,
    /// The thread's record ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<i64>,
    /// The dictionary the stored body was compressed against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dictionary: Option<i64>,
    /// Whether the store keeps the body compressed.
    pub compressed: bool,
    /// The block that keeps the entry, once it is packed with others.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<i64>,
    /// None for a remove; a put of `null` keeps its body as `null`.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    pub body: Option<serde_json::Value>,
}

/// A line of the live state as `shoal daemon dump --records` reads it:
/// first the state's sequence number, then each record it holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RecordLine {
    State(StateAt),
    Record(Record),
}

/// Where the live state stands: the log's last entry whose change it
/// holds, which a reader that resyncs reads on after.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct StateAt {
    pub sequence: Sequence,
}

/// A record the store holds in memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Record {
    pub kind: String,
    pub key: String,
    pub record: serde_json::Value,
}

/// A field that is present, `null` included, which only its absence leaves
/// `None`.
fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<serde_json::Value>, D::Error> {
    serde_json::Value::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests;
