//! Where an execution's record stands: running while a wrapper reports for
//! it, unknown while none does and the daemon cannot tell whether it runs.
use anyhow::{Result, bail};
use rusqlite::{Connection, params};
use shoal_ids::execution_ids::ExecutionId;
use shoal_store::Write;
use shoal_store::transitions::Transition;

use crate::state::ExecutionState;

shoal_store::lifecycle! {
    pub ExecutionLifecycle(ExecutionState) in executions.state by id: ExecutionId {
        Running => Unknown;
        Unknown => Running;
    }
}

/// Mark execution `id` running, as its wrapper reattaches. A wrapper that
/// reconnects to the daemon it left finds it running already.
pub fn mark_running(tx: &Write<'_>, id: &ExecutionId) -> Result<()> {
    use ExecutionState::{Running, Unknown};
    match ExecutionLifecycle::transition(tx, id, &[Unknown], Running)? {
        Transition::Moved | Transition::Stale(Running) => Ok(()),
        Transition::Stale(state) => bail!("execution {id} is {state}, not unknown"),
        Transition::Gone => bail!("execution record is missing"),
    }
}

/// Mark execution `id` of unknown state, as its end could not be verified.
/// One already unknown or forgotten needs nothing more.
pub fn mark_unknown(tx: &Write<'_>, id: &ExecutionId) -> Result<()> {
    use ExecutionState::{Running, Unknown};
    match ExecutionLifecycle::transition(tx, id, &[Running], Unknown)? {
        Transition::Moved | Transition::Stale(Unknown) | Transition::Gone => Ok(()),
        Transition::Stale(state) => bail!("execution {id} is {state}, not running"),
    }
}

/// Mark the executions a stopped daemon left running as of unknown state,
/// which the next one resolves once it sees whether they still run.
pub fn interrupt_running(tx: &Write<'_>) -> Result<()> {
    for id in &running_executions(tx)? {
        mark_unknown(tx, id)?;
    }
    Ok(())
}

/// Forget the execution `id`, which ended, while it is in `state`, or in
/// any state for none, with the retry of its failed turn that no restore
/// waits to deliver. Returns whether it was recorded.
pub fn forget(tx: &Write<'_>, id: &ExecutionId, state: Option<ExecutionState>) -> Result<bool> {
    let deleted = tx.execute(
        "DELETE FROM executions WHERE id=?1 AND (?2 IS NULL OR state=?2)",
        params![id, state],
    )? == 1;
    if deleted {
        crate::turn_retry::store::execution_ended(tx, id)?;
    }
    Ok(deleted)
}

/// The executions recorded as running.
fn running_executions(db: &Connection) -> Result<Vec<ExecutionId>> {
    Ok(db
        .prepare("SELECT id FROM executions WHERE state=?1")?
        .query_map([ExecutionState::Running], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
