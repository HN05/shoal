use anyhow::Result;
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_store::Write;

use crate::{agent::Agent, daemon::UsageRecords};

pub(crate) fn record_report(
    tx: &Write<'_>,
    usage: &dyn UsageRecords,
    reported: (&SpaceId, &AgentSessionId),
    execution: &ExecutionId,
) -> Result<()> {
    let agent =
        shoal_store::find_execution(&tx.state(), execution)?.and_then(|execution| execution.agent);
    if let Some(agent) = agent {
        usage.session_reported(tx, reported, (&agent, execution));
    }
    Ok(())
}

/// An end that keeps it, as one whose connection was lost leaves it unknown,
/// records nothing: the agent may still run.
pub(crate) fn record_end(
    tx: &Write<'_>,
    usage: &dyn UsageRecords,
    ended: (&SpaceId, &AgentSessionId),
    (agent, execution): (&Agent, &ExecutionId),
) -> Result<()> {
    if shoal_store::find_execution(&tx.state(), execution)?.is_none() {
        usage.agent_ended(tx, ended, (agent, execution));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
