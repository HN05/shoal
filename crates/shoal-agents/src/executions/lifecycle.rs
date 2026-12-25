//! An execution is unknown while no wrapper reports for it and the daemon
//! cannot tell whether it runs.
use anyhow::{Context, Result, bail};
use shoal_daemon_base::stops::StopRequest;
use shoal_ids::execution_ids::ExecutionId;
use shoal_store::Write;
use shoal_store::transitions::Transition;

use super::{records, stop_requests};
use crate::state::ExecutionState;
use decide::Stop;

pub mod decide;

/// A wrapper that reconnects to the daemon it left finds the phase it was in.
pub fn mark_reattached(tx: &Write<'_>, id: &ExecutionId) -> Result<ExecutionState> {
    use ExecutionState::Unknown;
    let phase = decide::reattached(stop_requests::get(&tx.state(), id).is_some());
    match records::transition(tx, id, &[Unknown], phase) {
        Transition::Moved => Ok(phase),
        Transition::Stale(Unknown) => bail!("execution {id} is unknown"),
        Transition::Stale(state) => Ok(state),
        Transition::Gone => bail!("execution record is missing"),
    }
}

/// An execution whose wrapper already reported its exit records none. Returns
/// whether the execution is ending, so its stop waits for its end.
pub fn record_stop(tx: &Write<'_>, id: &ExecutionId, request: &StopRequest) -> Result<bool> {
    use ExecutionState::{Running, Stopping};
    let phase = records::state(&tx.state(), id);
    match decide::stop(phase) {
        Stop::Record => {
            if phase == Some(Running)
                && records::transition(tx, id, &[Running], Stopping) != Transition::Moved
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

/// An execution already forgotten needs nothing more.
pub fn record_completion_step(
    tx: &Write<'_>,
    id: &ExecutionId,
    step: ExecutionState,
) -> Result<()> {
    let from = decide::completion_sources(step)
        .with_context(|| format!("{step} is no completion step"))?;
    match records::transition(tx, id, from, step) {
        Transition::Moved | Transition::Gone => Ok(()),
        Transition::Stale(state) if state == step => Ok(()),
        Transition::Stale(state) => bail!("execution {id} is {state}, not before {step}"),
    }
}

pub fn mark_unknown(tx: &Write<'_>, id: &ExecutionId) -> Result<()> {
    use ExecutionState::Unknown;
    let connected = connected_phases();
    match records::transition(tx, id, &connected, Unknown) {
        Transition::Moved | Transition::Stale(Unknown) | Transition::Gone => Ok(()),
        Transition::Stale(state) => bail!("execution {id} is {state}, not connected"),
    }
}

/// The next daemon resolves them once it sees whether they still run. Their
/// stop requests stay for the wrappers that reattach.
pub fn interrupt_connected(tx: &Write<'_>) -> Result<()> {
    for id in &records::connected(&tx.state()) {
        mark_unknown(tx, id)?;
    }
    Ok(())
}

/// Also forgets the retry of its failed turn that no restore waits to deliver.
/// Returns whether it was recorded.
pub fn forget(tx: &Write<'_>, id: &ExecutionId, state: Option<ExecutionState>) -> Result<bool> {
    let forgotten = records::remove(tx, id, state);
    if forgotten {
        crate::turn_retry::store::execution_ended(tx, id)?;
    }
    Ok(forgotten)
}

fn connected_phases() -> Vec<ExecutionState> {
    (ExecutionState::ALL.iter().copied())
        .filter(|state| state.connected())
        .collect()
}

#[cfg(test)]
mod tests;
