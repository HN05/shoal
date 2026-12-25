use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent_ends::EndCause;
use shoal_store::Write;

use super::store::{remove_entries, restores};
use crate::control::restart::renewal::cancel_renewals;
use crate::follow_ups::FollowUps;
use crate::restarts::failures::Failures;
use crate::saved_agents::rows;

/// No one else may hold the queue gate during the caller's transaction, which
/// either holds the gate or writes while it is free, so dispatch queues no
/// request and a restart records no restore meanwhile. A restore whose agent
/// already registered has left the queue.
pub fn cancel_restores(
    tx: &Write<'_>,
    id: &SpaceId,
    cause: &EndCause,
    failures: &Failures,
) -> Result<FollowUps> {
    let mut follow_ups = cancel_renewals(tx, id, failures)?;
    let mut cancelled = Vec::new();
    for (execution, _) in rows::restore_requests(&tx.state(), id) {
        follow_ups = follow_ups.and(rows::clear_restore_request(tx, &execution)?);
        cancelled.push(execution);
    }
    cancelled.extend(delete_stopped_restores(tx, id)?);
    for execution in &cancelled {
        follow_ups = follow_ups.and(rows::name_cancellation(tx, execution, cause)?);
    }
    Ok(follow_ups.and(FollowUps::settle(id)))
}

/// `shoal resume` still restores its stopped agents, but not the last sessions
/// no restore holds.
pub fn finish_work(tx: &Write<'_>, id: &SpaceId, failures: &Failures) -> Result<FollowUps> {
    let forgotten = rows::forget_last_sessions(tx, id)?;
    Ok(forgotten.and(cancel_restores(tx, id, &EndCause::WorkDone, failures)?))
}

fn delete_stopped_restores(tx: &Write<'_>, id: &SpaceId) -> Result<Vec<ExecutionId>> {
    let stopped = (restores(&tx.state()).into_iter())
        .filter(|queued| queued.space == *id && queued.restore.env.is_some());
    let mut cancelled = Vec::new();
    for queued in stopped {
        remove_entries(tx, std::slice::from_ref(&queued.id))?;
        cancelled.push(queued.execution);
    }
    Ok(cancelled)
}

#[cfg(test)]
mod tests;
