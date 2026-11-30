//! The test of each [`lifecycle!`](crate::lifecycle) declaration, and the
//! moves tests make to put a row in the state they start from.
use anyhow::{Context, Result, ensure};
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::WorkspaceState;

use crate::Write;
use crate::lifecycle::{WorkspaceLifecycle, lifecycle};
use crate::transitions::{LifecycleColumn, Transition};

/// Check that the schema has `L`'s table with its column and key.
pub fn declared<L: LifecycleColumn>() -> Result<()> {
    let db = super::migrated()?;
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

/// Move the workspace `id` from the state it holds to `state`, by a move
/// [`WorkspaceLifecycle`] declares.
pub fn put_workspace(db: &Write<'_>, id: &SpaceId, state: WorkspaceState) -> Result<()> {
    let current = lifecycle(db, id)?.context("no such workspace")?.state;
    let moved = WorkspaceLifecycle::transition(db, id, &[current], state)?;
    ensure!(moved == Transition::Moved, "{id} is {moved:?}");
    Ok(())
}

/// [`put_workspace`] in a transaction of its own on `db`, a database a test
/// opened itself, such as a daemon's.
pub fn put_workspace_in(db: &mut Connection, id: &str, state: WorkspaceState) -> Result<()> {
    let tx = super::write(db)?;
    put_workspace(&tx, &id.into(), state)?;
    tx.commit()
}
