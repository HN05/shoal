//! Resuming an execution a daemon restart left unknown, once the daemon has
//! rechecked that its processes are gone.
use anyhow::{Context as _, Result, ensure};

use crate::{client::connection::CommandPaths, state::ExecutionState};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::recovery::{ExecutionReport, ReconcileOptions};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::status::Inspection;

/// A daemon restart quarantines interrupted executions as unknown. Recovery
/// records are still safe to use once the daemon has rechecked that execution's
/// recorded processes are gone, so make that repair part of the restore itself. An
/// agent whose wrapper waits to restore it is stopped, not active.
pub async fn reconcile(
    paths: &CommandPaths,
    inspection: &Inspection,
    selected: Option<&ExecutionId>,
) -> Result<()> {
    let Some(selected) = selected else {
        return Ok(());
    };
    let Some(execution) = inspection
        .executions
        .iter()
        .find(|execution| execution.id == *selected)
    else {
        return Ok(());
    };
    ensure!(
        !execution.state.connected() || execution.stopped.is_some(),
        "selected execution is active; stop it before restoring"
    );
    if execution.state != ExecutionState::Unknown {
        return Ok(());
    }
    let reports = crate::client::recovery::reconcile(
        paths,
        Some(SpaceSelector::id(&inspection.workspace.id)),
        ReconcileOptions {
            repair: true,
            // A protection handoff is persisted only after Shoal has
            // decided to stop this agent. The pause path clears the child
            // identity before the daemon can restart, so the normal
            // launch-proof acknowledgement is unavailable even though
            // process scanning still proves that no survivor is visible.
            acknowledge_stopped: true,
            ..Default::default()
        },
    )
    .await?;
    let report = reports
        .into_iter()
        .next()
        .context("daemon returned no reconciliation report")?;
    ensure!(
        resolved(&report.executions, selected),
        "selected execution is still unresolved; stop what remains of it with shoal stop, then restore again"
    );
    Ok(())
}

/// Whether the repair resolved `selected`: it cleared it, or the daemon's
/// own reconciliation after a restart had already forgotten it.
fn resolved(executions: &[ExecutionReport], selected: &ExecutionId) -> bool {
    (executions.iter())
        .find(|execution| execution.id == *selected)
        .is_none_or(|execution| execution.cleared)
}

#[cfg(test)]
mod tests;
