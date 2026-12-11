//! The test of each [`lifecycle!`](crate::lifecycle) declaration, the
//! moves tests make to put a row in the state they start from, writing a
//! column no transition would, and reservations whose drop changes nothing.
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, ToSql, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::WorkspaceState;

use crate::lifecycle::{Abandon, Reservation};
use crate::transitions::LifecycleColumn;
use crate::{Schema, Write};

/// Check that `schema` has `L`'s table with its column and key.
pub fn declared<L: LifecycleColumn>(schema: &'static Schema) -> Result<()> {
    let beside_core = super::schemas::checked(schema).split_off(1);
    let db = super::migrated_with(&beside_core)?;
    let columns = db
        .prepare(&format!(
            "SELECT name FROM pragma_table_info('{}')",
            L::TABLE
        ))?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for column in [L::COLUMN, L::KEY] {
        ensure!(
            columns.iter().any(|name| name == column),
            "the schema has no {}.{column}; it has {columns:?}",
            L::TABLE
        );
    }
    Ok(())
}

/// Put the workspace `id` in `state`, from whatever state it holds, as a
/// test does to start there. `shoal-spaces` declares the moves its own code
/// makes, which tests of the crates below it cannot name.
pub fn put_workspace(db: &Write<'_>, id: &SpaceId, state: WorkspaceState) -> Result<()> {
    store(db, ("workspaces", "state", "id"), id, &state)?;
    let (_, workspace) = crate::spaces::row_records(db, id)?;
    let workspace = workspace.context("no workspace row")?;
    db.put_in_any_state(&crate::workspace_records::WorkspaceWriter::new(), workspace);
    Ok(())
}

/// [`put_workspace`], recording `error` with the state.
pub fn put_workspace_with(
    db: &Write<'_>,
    id: &SpaceId,
    state: WorkspaceState,
    error: Option<&str>,
) -> Result<()> {
    // Before the state: the triggers that journal a move read the error
    // in the record with it.
    super::seeds::set_workspace_error(db, id, error)?;
    put_workspace(db, id, state)
}

/// [`put_workspace`] in a transaction of its own on `db`, a database a test
/// opened itself, such as a daemon's.
pub fn put_workspace_in(db: &mut Connection, id: &str, state: WorkspaceState) -> Result<()> {
    let tx = super::write(db)?;
    put_workspace(&tx, &id.into(), state)?;
    tx.commit()
}

/// Store `text` in `L`'s column of the row `id`, whatever it holds and
/// whether or not `text` names a state, as a test that damages a row, or
/// repairs it, does.
pub fn overwrite<L: LifecycleColumn>(db: &Write<'_>, id: &L::Id, text: &str) -> Result<()> {
    store(db, (L::TABLE, L::COLUMN, L::KEY), id, &text)
}

/// Store `value` in the column of `table` of the row whose `key` is `id`.
fn store(
    db: &Write<'_>,
    (table, column, key): (&str, &str, &str),
    id: &dyn ToSql,
    value: &dyn ToSql,
) -> Result<()> {
    let written = db.execute(
        &format!("UPDATE {table} SET {column}=?1 WHERE {key}=?2"),
        params![value, id],
    )?;
    ensure!(written == 1, "{table} has no row {key} names");
    Ok(())
}

/// Leaves held the workspace of a reservation a test dropped before it
/// ended, as a daemon that stops leaves it.
struct Kept;

impl Abandon for Kept {
    fn abandoned(&self, _: &Reservation) {}
}

/// What a test's reservation does once dropped before it ended: nothing.
pub fn kept() -> Arc<dyn Abandon> {
    Arc::new(Kept)
}
