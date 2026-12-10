//! What the daemon records of a space's agent, which settling the agent
//! account on the issues the space links reads.
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_links::daemon::SpaceAgent;
use shoal_store::State;

use crate::daemon::{Manager, agent_queue};

/// What the store records of a space's agent.
struct AgentRecord {
    /// Whether the space's work is done.
    done: bool,
    /// Whether it has an agent that runs, is queued, restarts or waits for
    /// a conversion to restart it.
    present: bool,
}

impl Manager {
    /// What the store records of the agent of the space `id`, which
    /// settling the agent account on its issues reads.
    pub(in crate::daemon::links) async fn issue_agent(&self, id: &SpaceId) -> Result<SpaceAgent> {
        let owned = id.to_owned();
        let (record, sleeps) = (self.store)
            .read(move |tx| Ok((agent_record(tx, &owned)?, agent_sleeps(tx.state(), &owned))))
            .await?;
        Ok(SpaceAgent {
            done: record.done,
            present: record.present || sleeps,
        })
    }
}

/// Whether the agent of the space `id` is asleep, stopped by Shoal with a
/// restore requested that the agent queue has yet to take.
fn agent_sleeps(state: &State, id: &SpaceId) -> bool {
    !shoal_agents::saved_agents::rows::restore_requests(state, id).is_empty()
}

/// What the store records of the agent of the space `id`.
fn agent_record(db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<AgentRecord> {
    let recorded = recorded_outside_queue(db, id)?;
    Ok(AgentRecord {
        done: recorded.done,
        present: recorded.present || agent_queue::store::queues_agent_of(db, id)?,
    })
}

/// What the store records of the agent of the space `id` outside the agent
/// queue: an agent that runs, or a conversion that waits to restart it.
fn recorded_outside_queue(db: &shoal_store::Read<'_>, id: &SpaceId) -> Result<AgentRecord> {
    let done = shoal_spaces::spaces::done::is_done(db.state(), id);
    let runs = (crate::daemon::store::executions(db.state(), id)?.iter())
        .any(|execution| execution.agent.is_some());
    Ok(AgentRecord {
        done,
        present: runs || shoal_spaces::conversions::pending::conversion(db.state(), id)?.is_some(),
    })
}

#[cfg(test)]
mod tests;
