//! Where an execution's record stands: running while a wrapper reports for
//! it, stopping once the daemon asked it to stop, then through the steps
//! that record its reported exit, and unknown while no wrapper reports for
//! it and the daemon cannot tell whether it runs.
use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OptionalExtension, params};
use shoal_daemon_base::stops::StopRequest;
use shoal_ids::execution_ids::ExecutionId;
use shoal_store::Write;
use shoal_store::transitions::Transition;

use super::stop_requests;
use crate::state::ExecutionState;
use decide::Stop;

pub mod decide;

shoal_store::lifecycle! {
    pub ExecutionLifecycle(ExecutionState) in executions.state by id: ExecutionId {
        Running => Stopping, Finished, Verifying, Unknown;
        Stopping => Finished, Verifying, Unknown;
        Finished => StoppingSurvivors, Verifying, Unknown;
        StoppingSurvivors => Verifying, Unknown;
        Verifying => Unknown;
        Unknown => Running, Stopping;
    }
}

/// Mark execution `id` connected again, as its wrapper reattaches:
/// stopping when the daemon recorded a stop request for it, else running.
/// A wrapper that reconnects to the daemon it left finds the phase it was
/// in. Returns that phase.
pub fn mark_reattached(tx: &Write<'_>, id: &ExecutionId) -> Result<ExecutionState> {
    use ExecutionState::Unknown;
    let phase = decide::reattached(stop_requests::get(&tx.state(), id).is_some());
    match ExecutionLifecycle::transition(tx, id, &[Unknown], phase)? {
        Transition::Moved => Ok(phase),
        Transition::Stale(Unknown) => bail!("execution {id} is unknown"),
        Transition::Stale(state) => Ok(state),
        Transition::Gone => bail!("execution record is missing"),
    }
}

/// Record that the daemon asks the connected execution `id` to stop for
/// `request`, which replaces a request asked before. An execution whose
/// wrapper already reported its exit records none. Returns whether the
/// execution is ending, so its stop waits for its end.
pub fn record_stop(tx: &Write<'_>, id: &ExecutionId, request: &StopRequest) -> Result<bool> {
    use ExecutionState::{Running, Stopping};
    let phase = phase(tx, id)?;
    match decide::stop(phase) {
        Stop::Record => {
            if phase == Some(Running)
                && ExecutionLifecycle::transition(tx, id, &[Running], Stopping)?
                    != Transition::Moved
            {
                bail!("execution {id} left running during its stop");
            }
            stop_requests::put(tx, id, request);
            Ok(true)
        }
        Stop::AwaitEnd => Ok(true),
        Stop::Nothing => Ok(false),
    }
}

/// Move the connected execution `id` on to the completion step `step` of
/// its reported exit: finished, stopping its survivors or verifying. A
/// connection that failed goes straight to verifying. One already forgotten
/// needs nothing more.
pub fn record_completion_step(
    tx: &Write<'_>,
    id: &ExecutionId,
    step: ExecutionState,
) -> Result<()> {
    let from = decide::completion_sources(step)
        .with_context(|| format!("{step} is no completion step"))?;
    match ExecutionLifecycle::transition(tx, id, from, step)? {
        Transition::Moved | Transition::Gone => Ok(()),
        Transition::Stale(state) if state == step => Ok(()),
        Transition::Stale(state) => bail!("execution {id} is {state}, not before {step}"),
    }
}

/// Mark execution `id` of unknown state, as its end could not be verified.
/// One already unknown or forgotten needs nothing more.
pub fn mark_unknown(tx: &Write<'_>, id: &ExecutionId) -> Result<()> {
    use ExecutionState::Unknown;
    let connected = connected_phases();
    match ExecutionLifecycle::transition(tx, id, &connected, Unknown)? {
        Transition::Moved | Transition::Stale(Unknown) | Transition::Gone => Ok(()),
        Transition::Stale(state) => bail!("execution {id} is {state}, not connected"),
    }
}

/// Mark the executions a stopped daemon left connected as of unknown
/// state, which the next one resolves once it sees whether they still
/// run. Their stop requests stay for the wrappers that reattach.
pub fn interrupt_connected(tx: &Write<'_>) -> Result<()> {
    for id in &connected_executions(tx)? {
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

/// The phase execution `id` is in; none once it is forgotten.
fn phase(db: &Connection, id: &ExecutionId) -> Result<Option<ExecutionState>> {
    Ok(db
        .query_row("SELECT state FROM executions WHERE id=?1", [id], |row| {
            row.get(0)
        })
        .optional()?)
}

/// Every phase in which a wrapper reports for the execution.
fn connected_phases() -> Vec<ExecutionState> {
    (ExecutionState::ALL.iter().copied())
        .filter(|state| state.connected())
        .collect()
}

/// The executions recorded in a connected phase.
fn connected_executions(db: &Connection) -> Result<Vec<ExecutionId>> {
    Ok(db
        .prepare("SELECT id FROM executions WHERE state<>?1")?
        .query_map([ExecutionState::Unknown], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests;
