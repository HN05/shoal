use anyhow::Result;
use rusqlite::Connection;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::space_ids::SpaceId;
use shoal_store::among::Among;
use shoal_store::kinds::{Index, OnRemove, Reference};
use shoal_store::{Key, Read, State, Write};

use crate::{
    follow_ups::{FollowUp, FollowUps},
    model::{ReadWorktree, SpaceRef},
    notifications::AlertKind,
};

shoal_store::stored_record! {
    /// A space that reads a workspace's worktree, which goes with either.
    pub(crate) ReadKind(Reading) kind space_reads {
        const REFERENCES: &'static [Reference<Reading>] = &[
            Reference::table(
                "reader",
                ("spaces", "id"),
                |reading| Some(Key::new(reading.reader_id.as_str())),
                OnRemove::Cascade,
            ),
            Reference::table(
                "read",
                ("workspaces", "id"),
                |reading| Some(Key::new(reading.read_id.as_str())),
                OnRemove::Cascade,
            ),
        ];
        const INDEXES: &'static [Index<Reading>] = &[BY_READER, BY_READ];

        fn key(reading: &Reading) -> Key {
            key(&reading.reader_id, &reading.read_id)
        }

        fn space(reading: &Reading) -> Option<SpaceId> {
            Some(reading.reader_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = ReadWriter;
    samples = tests::readings();
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Reading {
    reader_id: SpaceId,
    read_id: SpaceId,
}

const BY_READER: Index<Reading> = Index {
    name: "by_reader",
    key: |reading| Some(Key::new(reading.reader_id.as_str())),
};

const BY_READ: Index<Reading> = Index {
    name: "by_read",
    key: |reading| Some(Key::new(reading.read_id.as_str())),
};

fn key(reader: &SpaceId, read: &SpaceId) -> Key {
    Key::of(&[reader.as_str(), read.as_str()])
}

/// `reader` reads the worktree of the workspace `read`, which it may do
/// already.
pub fn record(tx: &Write<'_>, reader: &SpaceId, read: &SpaceId) {
    let (reader_id, read_id) = (reader.clone(), read.clone());
    tx.put(&ReadWriter::new(), Reading { reader_id, read_id });
}

/// `reader` no longer reads the worktree of `read`.
pub fn forget(tx: &Write<'_>, reader: &SpaceId, read: &SpaceId) {
    tx.remove(&ReadWriter::new(), &key(reader, read));
}

/// The worktrees `reader` reads, by name.
pub fn of(db: &Read<'_>, reader: &SpaceId) -> Result<Vec<ReadWorktree>> {
    let ids = read_ids(db.state(), reader);
    let mut read = worktrees(db, &Among::new(&ids))?;
    read.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    Ok(read)
}

/// The spaces that read the worktree of `read`, by name.
pub fn readers(db: &Read<'_>, read: &SpaceId) -> Result<Vec<SpaceRef>> {
    let index = Key::new(read.as_str());
    let ids: Vec<SpaceId> = (db.state().find::<ReadKind>(&BY_READ, &index))
        .map(|reading| reading.reader_id.clone())
        .collect();
    Ok(crate::tree::by_name(space_refs(db, &Among::new(&ids))?))
}

/// The spaces whose worktrees `reader` reads.
pub fn read_ids(state: &State, reader: &SpaceId) -> Vec<SpaceId> {
    let index = Key::new(reader.as_str());
    (state.find::<ReadKind>(&BY_READER, &index))
        .map(|reading| reading.read_id.clone())
        .collect()
}

/// The space `read` loses its worktree here, by its removal, conversion or
/// move, which ends every reading of it. Returns what tells each reader.
pub fn end(tx: &Write<'_>, read: &SpaceId) -> Result<FollowUps> {
    let shown = crate::store::spaces::shown(tx, read)?;
    let index = Key::new(read.as_str());
    let readers: Vec<SpaceId> = (tx.state().find::<ReadKind>(&BY_READ, &index))
        .map(|reading| reading.reader_id.clone())
        .collect();
    for reader in &readers {
        forget(tx, reader, read);
    }
    let message = format!(
        "Space {shown} no longer has its worktree on this machine, so this space no longer reads it."
    );
    Ok(
        (readers.into_iter()).fold(FollowUps::default(), |told, reader| {
            told.then(FollowUp::TellAgent(
                reader,
                AlertKind::ReadEnded,
                message.clone(),
            ))
        }),
    )
}

fn worktrees(db: &Connection, among: &Among) -> Result<Vec<ReadWorktree>> {
    let sql = format!(
        "SELECT spaces.id,spaces.number,spaces.record,workspaces.path FROM spaces
            JOIN workspaces ON workspaces.id=spaces.id WHERE {}",
        Among::condition("spaces.id")
    );
    let mut statement = db.prepare_cached(&sql)?;
    let rows = statement.query_map([among], |row| {
        Ok(ReadWorktree {
            id: row.get("id")?,
            number: row.get("number")?,
            name: shoal_store::space_records::name(row, "record")?,
            path: row.get::<_, String>("path")?.into(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn space_refs(db: &Connection, among: &Among) -> Result<Vec<SpaceRef>> {
    let sql = format!(
        "SELECT {} FROM spaces LEFT JOIN workspaces USING(id) WHERE {}",
        shoal_store::tree::SPACE_REF_COLUMNS,
        Among::condition("spaces.id")
    );
    let mut statement = db.prepare_cached(&sql)?;
    let rows = statement.query_map([among], shoal_store::tree::space_ref)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
