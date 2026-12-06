//! The index of edit entries, `edit_entries`: each entry's space, range of
//! edit numbers and thread, so an edit is found by its number, and a
//! thread's edits by the thread, without reading the log. Its record names
//! the file versions the entry's edits made, which the space's ref keeps.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, Row, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::time::UnixTime;
use shoal_store::{Write, log::Sequence, records::Json};

shoal_store::stored_record! {
    /// What an index row keeps of its entry beside the columns.
    pub(super) IndexRecord(StoredIndex) in edit_entries.record;
    schema = crate::SCHEMA;
    samples = tests::samples();
}

/// The file versions an entry's edits made, each once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(super) struct StoredIndex {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blobs: Vec<String>,
}

/// An entry as the index keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Indexed {
    pub sequence: Sequence,
    pub space: SpaceId,
    pub first: u32,
    pub last: u32,
    /// The thread its edits were recorded for while the thread lasts.
    pub thread: Option<i64>,
}

impl Indexed {
    /// How many edits it holds.
    pub(super) fn count(&self) -> u32 {
        self.last - self.first + 1
    }
}

/// The columns [`indexed`] reads, in its order.
const COLUMNS: &str = "e.sequence,e.space_id,e.first,e.last,e.thread_id";

fn indexed(row: &Row<'_>) -> rusqlite::Result<Indexed> {
    Ok(Indexed {
        sequence: row.get(0)?,
        space: row.get(1)?,
        first: row.get(2)?,
        last: row.get(3)?,
        thread: row.get(4)?,
    })
}

/// Index `indexed`, an entry of edits of the repository `repository` made
/// at `made_at`, which keeps `stored`.
pub(super) fn insert(
    tx: &Write<'_>,
    indexed: &Indexed,
    repository: &RepositoryId,
    made_at: UnixTime,
    stored: StoredIndex,
) -> Result<()> {
    tx.prepare_cached(
        "INSERT INTO edit_entries(sequence,space_id,repository_id,first,last,thread_id,made_at,
                record)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
    )?
    .execute(params![
        indexed.sequence,
        indexed.space,
        repository,
        indexed.first,
        indexed.last,
        indexed.thread,
        made_at,
        Json::<IndexRecord>::new(stored)
    ])?;
    Ok(())
}

/// The file versions the entries of the space `space` made.
pub(super) fn blobs_of_space(db: &Connection, space: &SpaceId) -> Result<Vec<String>> {
    let mut statement = db.prepare_cached("SELECT record FROM edit_entries WHERE space_id=?1")?;
    let stored = statement.query_map([space], |row| row.get::<_, Json<IndexRecord>>(0))?;
    let mut blobs = Vec::new();
    for stored in stored {
        blobs.extend(stored?.into_inner().blobs);
    }
    Ok(blobs)
}

/// The entry that holds the edit `number` of the space `space`.
pub(super) fn holding(db: &Connection, space: &SpaceId, number: u32) -> Result<Option<Indexed>> {
    let found = (db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM edit_entries e WHERE e.space_id=?1 AND e.first<=?2
            ORDER BY e.first DESC LIMIT 1"
    ))?)
    .query_row(params![space, number], indexed)
    .optional()?;
    Ok(found.filter(|found| found.last >= number))
}

/// The newest entries of the space `space` that hold its latest `edits`
/// edits, newest first.
pub(super) fn newest(db: &Connection, space: &SpaceId, edits: u32) -> Result<Vec<Indexed>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM edit_entries e WHERE e.space_id=?1 ORDER BY e.first DESC"
    ))?;
    let mut rows = statement.query([space])?;
    let (mut found, mut held) = (Vec::new(), 0);
    while held < edits
        && let Some(row) = rows.next()?
    {
        let entry = indexed(row)?;
        held += entry.count();
        found.push(entry);
    }
    Ok(found)
}

/// The entries that hold an edit for one of the threads `threads`: those
/// recorded for one, and those whose edits a state record moved into one.
pub(super) fn of_threads(db: &Connection, threads: &[i64]) -> Result<Vec<Indexed>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM edit_entries e
            WHERE e.thread_id IN (SELECT value FROM json_each(?1))
        UNION SELECT {COLUMNS} FROM edit_states s JOIN edit_entries e
            ON e.sequence=(SELECT sequence FROM edit_entries
                WHERE space_id=s.space_id AND first<=s.number ORDER BY first DESC LIMIT 1)
            WHERE s.thread_id IN (SELECT value FROM json_each(?1))
        ORDER BY 1"
    ))?;
    let found = statement.query_map([serde_json::to_string(threads)?], indexed)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// The entries `sequences` names, in sequence order.
pub(super) fn at(db: &Connection, sequences: &[Sequence]) -> Result<Vec<Indexed>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM edit_entries e
            WHERE e.sequence IN (SELECT value FROM json_each(?1)) ORDER BY e.sequence"
    ))?;
    let numbers: Vec<i64> = sequences.iter().map(|sequence| sequence.get()).collect();
    let found = statement.query_map([serde_json::to_string(&numbers)?], indexed)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// The entries of the space `space`, in sequence order.
pub(super) fn of_space(db: &Connection, space: &SpaceId) -> Result<Vec<Indexed>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM edit_entries e WHERE e.space_id=?1 ORDER BY e.sequence"
    ))?;
    let found = statement.query_map([space], indexed)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// Every entry, in sequence order.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn every(db: &Connection) -> Result<Vec<Indexed>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM edit_entries e ORDER BY e.sequence"
    ))?;
    let found = statement.query_map([], indexed)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// Whether the space `space` has an entry.
pub(super) fn has_entries(db: &Connection, space: &SpaceId) -> Result<bool> {
    shoal_store::exists(db, "SELECT 1 FROM edit_entries WHERE space_id=?1", [space])
}

/// The spaces with entries of edits in the repository `repository`.
pub(super) fn spaces_in(db: &Connection, repository: &RepositoryId) -> Result<Vec<SpaceId>> {
    let mut statement =
        db.prepare_cached("SELECT DISTINCT space_id FROM edit_entries WHERE repository_id=?1")?;
    let found = statement.query_map([repository], |row| row.get(0))?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// What keeps an entry `e`: the thread it was recorded for, a thread a
/// state record moved one of its edits into, or a post that points at one.
const UNKEPT: &str = "e.thread_id IS NULL
    AND NOT EXISTS (SELECT 1 FROM edit_states s WHERE s.space_id=e.space_id
        AND s.number BETWEEN e.first AND e.last AND s.thread_id IS NOT NULL)
    AND NOT EXISTS (SELECT 1 FROM thread_post_edits p WHERE p.sequence=e.sequence)";

/// Up to `limit` of the oldest entries of the repository `repository` made
/// before `before` that nothing keeps.
pub(super) fn unkept_before(
    db: &Connection,
    repository: &RepositoryId,
    before: UnixTime,
    limit: u32,
) -> Result<Vec<Indexed>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM edit_entries e WHERE e.repository_id=?1 AND e.made_at<?2
            AND {UNKEPT} ORDER BY e.made_at LIMIT ?3"
    ))?;
    let found = statement.query_map(params![repository, before, limit], indexed)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// The entries of the space `space` that nothing keeps.
pub(super) fn unkept_of_space(db: &Connection, space: &SpaceId) -> Result<Vec<Indexed>> {
    let mut statement = db.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM edit_entries e WHERE e.space_id=?1 AND {UNKEPT}
            ORDER BY e.sequence"
    ))?;
    let found = statement.query_map([space], indexed)?;
    Ok(found.collect::<rusqlite::Result<_>>()?)
}

/// Drop the entry `indexed` from the index.
pub(super) fn delete(tx: &Write<'_>, indexed: &Indexed) -> Result<()> {
    tx.prepare_cached("DELETE FROM edit_entries WHERE sequence=?1")?
        .execute([indexed.sequence])?;
    Ok(())
}

#[cfg(test)]
mod tests;
