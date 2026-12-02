//! The store's change log as the daemon reads it out. `docs/design/daemon.md`,
//! under Change log, says what the log keeps.
use std::{fmt, str::FromStr};

use anyhow::{Context, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_states::states;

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
