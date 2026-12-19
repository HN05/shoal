//! Fixtures the tests of the store and of the crates over it share.
use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::Connection;

use crate::{Read, Schema, Schemas, Store, Write};

pub mod journal;
pub mod lifecycles;
pub mod queries;
pub mod records;
pub mod refusals;
pub mod schemas;
pub mod seeds;
pub mod watches;

/// Skip the syncs to disk that carry `db`'s commits through a power loss,
/// which no test outlives: where `TMPDIR`'s disk syncs slowly, they take
/// seconds of a test that migrates a database.
pub fn skip_syncs(db: &Connection) -> rusqlite::Result<()> {
    db.pragma_update(None, "synchronous", "OFF")
}

/// The database at `path` as a test's fixture opens it, with [`skip_syncs`]
/// and the functions the store's triggers call.
pub fn open_database(path: impl AsRef<Path>) -> rusqlite::Result<Connection> {
    let db = Connection::open(path)?;
    skip_syncs(&db)?;
    crate::journal::register(&db)?;
    Ok(db)
}

/// A database in memory with the current core schema.
pub fn migrated() -> Result<Connection> {
    migrated_with(&[])
}

/// A database in memory with the current core schema and `schemas`, and
/// what opening the store adds.
pub fn migrated_with(schemas: &[&'static Schema]) -> Result<Connection> {
    let mut db = Connection::open_in_memory()?;
    crate::schema::migrate::migrate(&mut db, &crate::schema::with_core(schemas))?;
    let tx = write(&mut db)?;
    crate::log::dictionaries::insert_shipped(&tx)?;
    tx.commit()?;
    Ok(db)
}

/// A write transaction on a test's own connection, for a test that calls
/// functions that write. Dropping it rolls its changes back. Its commit
/// refuses the records of kinds outside core, which
/// [`write_with`] writes.
pub fn write(db: &mut Connection) -> Result<Write<'_>> {
    Write::begin(db)
}

/// Run `seed`, such as a seed of [`seeds`], in a [`write`] on a test's own
/// connection and commit it, so that the test reads what it recorded.
pub fn seeded<T>(db: &mut Connection, seed: impl FnOnce(&Write<'_>) -> Result<T>) -> Result<T> {
    let tx = write(db)?;
    let seeded = seed(&tx)?;
    tx.commit()?;
    Ok(seeded)
}

/// [`write`] over a database of a test's own tables, without the store's
/// log, which holds no records.
#[cfg(test)]
pub(crate) fn write_tables(db: &mut Connection) -> Result<Write<'_>> {
    let live = std::sync::Arc::new(crate::store::Live::loaded(db, &[])?);
    Write::begin_live(db, live)
}

/// [`write`], over the records of the kinds of `schemas` as well as
/// core's, which the database holds.
pub fn write_with<'c>(db: &'c mut Connection, schemas: Schemas) -> Result<Write<'c>> {
    let all = crate::schema::with_core(schemas);
    let live = std::sync::Arc::new(crate::store::Live::loaded(db, &all)?);
    Write::begin_live(db, live)
}

/// A read of `db`'s tables, with the records of the kinds of `schemas`
/// and of core's that the database holds, for a test that reads on its own
/// connection.
pub fn read_with(db: &Connection, schemas: Schemas) -> Result<Read<'_>> {
    let all = crate::schema::with_core(schemas);
    let live = crate::store::Live::loaded(db, &all)?;
    Ok(Read::new(db, (*live.state()).clone()))
}

/// The keys of the records of `kind` the store in `db` keeps, read
/// without their types, for a test whose package links none of the kind's.
pub fn kept_keys(db: &Connection, kind: &str) -> Result<Vec<String>> {
    let kept = crate::state::load::kept(db)?;
    let records = kept
        .records
        .get(kind)
        .into_iter()
        .flat_map(|records| records.keys());
    Ok(records.map(|key| key.as_str().to_owned()).collect())
}

/// The records of `kind` the store in `db` keeps, each by its key as
/// JSON, read without their types, for a test whose package links none of
/// the kind's.
pub fn kept_records(db: &Connection, kind: &str) -> Result<Vec<(String, serde_json::Value)>> {
    let kept = crate::state::load::kept(db)?;
    let records = kept.records.get(kind).into_iter().flatten();
    records
        .map(|(key, body)| Ok((key.as_str().to_owned(), rmp_serde::from_slice(body)?)))
        .collect()
}

/// Put `record` as the record `key` of `kind`, in `space`, into the store
/// in `db`, which no store holds open, for a test whose package links none
/// of the kind's types. Nothing checks the record against its kind.
pub fn put_kept(
    db: &Connection,
    kind: &str,
    key: &str,
    space: Option<&str>,
    record: &serde_json::Value,
) -> Result<()> {
    let space = space.map(|space| shoal_ids::space_ids::SpaceId::from(space.to_owned()));
    crate::kinds::put_moved(db, kind, &crate::Key::new(key), space.as_ref(), record)
}

/// Remove the record `key` of `kind` from the store in `db`, which no
/// store holds open, for a test whose package links none of the kind's
/// types. Nothing checks what refers to the record.
pub fn remove_kept(db: &Connection, kind: &str, key: &str) -> Result<()> {
    let now = shoal_protocol::time::UnixTime::now();
    crate::log::append_state(db, now, None, kind, key, crate::log::Packed::Remove)?;
    Ok(())
}

/// The store at `path` with core alone, as [`Store::open`] opens it but
/// with [`skip_syncs`] on its connection.
pub async fn unsynced_store(path: PathBuf) -> Result<Store> {
    unsynced_store_with(path, &[]).await
}

/// [`unsynced_store`] with core and `schemas`.
pub async fn unsynced_store_with(path: PathBuf, schemas: Schemas) -> Result<Store> {
    Store::open_with(path, schemas, crate::store::Syncs::Skipped).await
}

/// Each execution's ID and state, each as `text_rows` prints a row of
/// them.
pub fn execution_states(state: &crate::State) -> Result<Vec<String>> {
    (crate::executions::all(state).into_iter())
        .map(|execution| {
            Ok(serde_json::to_string(&[
                execution.id.as_str(),
                execution.state.as_str(),
            ])?)
        })
        .collect()
}

/// Each workspace's ID, state and error, each as `text_rows` prints a row
/// of them.
pub fn workspace_states(state: &crate::State) -> Result<Vec<String>> {
    (crate::spaces::workspace_rows(state))
        .map(|workspace| {
            let values = [
                Some(workspace.id.to_string()),
                Some(workspace.state.to_string()),
                workspace.record.error.clone(),
            ];
            Ok(serde_json::to_string(&values)?)
        })
        .collect()
}

/// Each row that one of `queries` selects, as the JSON array of its
/// columns, each text or null, sorted.
pub fn text_rows(db: &Connection, queries: &[&str]) -> Result<Vec<String>> {
    let mut rows = Vec::new();
    for query in queries {
        let mut statement = db.prepare(query)?;
        let columns = statement.column_count();
        let mut selected = statement.query([])?;
        while let Some(row) = selected.next()? {
            let values = (0..columns)
                .map(|column| row.get::<_, Option<String>>(column))
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows.push(serde_json::to_string(&values)?);
        }
    }
    rows.sort();
    Ok(rows)
}

pub async fn set_writer_read_only(store: &Store, read_only: bool) {
    store
        .run(move |db| {
            db.pragma_update(None, "query_only", read_only)?;
            Ok(())
        })
        .await
        .unwrap();
}
