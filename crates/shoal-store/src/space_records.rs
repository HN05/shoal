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

use std::collections::BTreeMap;
use std::path::PathBuf;

use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::SpaceTask;

use crate::Key;
use crate::kinds::{Index, OnRemove, Reference};
use crate::records::Json;
use crate::repositories::RepositoryKind;

crate::stored_record! {
    /// What a space's row keeps beside its keys and where it runs.
    pub SpaceRecord(StoredSpace) in spaces.record;
    samples = tests::spaces();
}

crate::stored_record! {
    /// A space: where it runs, the number people select it by, and its
    /// record. Core keeps the spaces, which every subsystem's records name,
    /// and `shoal-spaces` alone writes them.
    pub SpaceKind(SpaceRow) kind spaces {
        const REFERENCES: &'static [Reference<SpaceRow>] = &[REPOSITORY];
        const UNIQUE: &'static [Index<SpaceRow>] = &[BY_NUMBER];
        const INDEXES: &'static [Index<SpaceRow>] = &[BY_REPOSITORY];

        fn key(space: &SpaceRow) -> Key {
            Key::new(space.id.as_str())
        }

        fn space(space: &SpaceRow) -> Option<SpaceId> {
            Some(space.id.clone())
        }

        fn built_in() -> Vec<SpaceRow> {
            vec![
                built_in(SpaceId::ROOT, Some(SpaceNumber::default()), "user", "root"),
                built_in(SpaceId::SYSTEM, None, "system", "system"),
            ]
        }
    }
    schema = crate::CORE;
    writer = pub SpaceWriter;
    samples = tests::space_rows();
}

/// The built-in space `id`, which lists leave out.
fn built_in(id: &str, number: Option<SpaceNumber>, name: &str, mode: &str) -> SpaceRow {
    SpaceRow {
        id: SpaceId::from(id.to_owned()),
        repository_id: None,
        number,
        narrowing: BTreeMap::new(),
        root_dir: None,
        disposable: false,
        task: None,
        record: StoredSpace {
            name: SpaceName::from(name.to_owned()),
            mode: Some(ModeName::from(mode)),
            created_at: UnixTime::from_seconds(0),
            hidden: true,
        },
    }
}

/// A space goes with its repository.
const REPOSITORY: Reference<SpaceRow> = Reference::kind::<RepositoryKind>(
    "repository",
    |space| (space.repository_id.as_ref()).map(|id| Key::new(id.as_str())),
    OnRemove::Cascade,
);

/// The space each number selects.
pub const BY_NUMBER: Index<SpaceRow> = Index {
    name: "by_number",
    key: |space| (space.number).map(|number| Key::new(number.get().to_string())),
};

/// The spaces of each repository.
pub const BY_REPOSITORY: Index<SpaceRow> = Index {
    name: "by_repository",
    key: |space| (space.repository_id.as_ref()).map(|id| Key::new(id.as_str())),
};

/// A space as its record keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SpaceRow {
    pub id: SpaceId,
    /// None for a chat without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repository_id: Option<RepositoryId>,
    /// None for a built-in space.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub number: Option<SpaceNumber>,
    /// Each key its agents' `--permission` narrowing sets, with its value.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub narrowing: BTreeMap<String, String>,
    /// Where a space without a repository started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_dir: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disposable: bool,
    /// The task the daemon runs for it, while it waits or runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<SpaceTask>,
    #[serde(flatten)]
    pub record: StoredSpace,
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
