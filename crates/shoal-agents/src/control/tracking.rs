use super::{Agents, Daemon, ExecutionId, FollowUps, SpaceId, TrackedAgent, log};
use crate::daemon::Records;
use crate::model::Space;
use anyhow::Result;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::launches::LaunchSource;
use shoal_store::Write;
use std::time::Duration;

#[derive(Clone)]
pub(super) enum Change {
    Tracking(SpaceId),
    Narrowing,
}

impl Change {
    fn follow_ups(&self) -> FollowUps {
        match self {
            Self::Tracking(space) => FollowUps::settle(space),
            Self::Narrowing => FollowUps::default(),
        }
    }
}

impl Agents {
    /// Track `agent`, which a wrapper registers to run as `id` in `space`
    /// and which restores its record when `recover`. An agent that the queue
    /// entry `entry` started takes the entry over and continues the restart
    /// whose start the entry is, in the transaction that records the agent.
    /// That happens under the space's restart decision claim, so a request
    /// decides on the agent's restarts before the agent is tracked and its
    /// restart follows it, or after. A refused transaction tracks nothing.
    /// Returns what made the entry's launch.
    pub async fn track_registered_agent(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        (id, agent, recover): (&ExecutionId, &TrackedAgent, bool),
        entry: Option<&QueueEntryId>,
    ) -> Result<Option<LaunchSource>> {
        let _deciding = match entry {
            Some(_) => (self.claim_restart_decision(&space.id).await)
                .inspect_err(|error| log!("restart decisions of {} not held: {error:#}", space.id))
                .ok(),
            None => None,
        };
        let (execution, tracked) = (id.to_owned(), agent.clone());
        let (entry, space_id, records) = (entry.cloned(), space.id.clone(), self.records.clone());
        let (follow_ups, taken) = (self.store)
            .write(move |tx| {
                let change = Change::Tracking(space_id.clone());
                let tracking = record(tx, &*records, &execution, &tracked, change)?;
                let Some(entry) = entry else {
                    return Ok((tracking, None));
                };
                let continued = crate::restarts::record::registered(tx, &entry, &execution)?;
                let taken = crate::queue::entries::take_entry(tx, &entry, &space_id)?;
                Ok((tracking.and(continued), taken))
            })
            .await?;
        let (space_id, name) = (&space.id, &space.name);
        (self.remember_agent(daemon, id, agent, space_id, name, recover, Duration::ZERO)).await;
        self.follow_up(daemon, follow_ups).await;
        Ok(taken.and_then(|taken| self.took_queue_entry(taken)))
    }

    pub(super) async fn record_execution_agent(
        &self,
        daemon: &dyn Daemon,
        id: &ExecutionId,
        agent: &TrackedAgent,
        change: Change,
    ) {
        let (execution, agent) = (id.to_owned(), agent.clone());
        let records = self.records.clone();
        let event = change.clone();
        let recorded = self
            .store
            .write(move |tx| record(tx, &*records, &execution, &agent, change))
            .await;
        let follow_ups = recorded.unwrap_or_else(|error| {
            log!("agent of execution {id} not recorded: {error:#}");
            // Tracking continues in memory even when the store rejected the update.
            event.follow_ups()
        });
        self.follow_up(daemon, follow_ups).await;
    }
}

fn record(
    tx: &Write<'_>,
    records: &dyn Records,
    execution: &ExecutionId,
    agent: &TrackedAgent,
    change: Change,
) -> anyhow::Result<FollowUps> {
    crate::executions::records::update(tx, execution, |record| {
        record.agent = Some(agent.name.clone());
        record.model = agent.model.model.clone();
        record.effort = agent.model.effort.clone();
        record.mode = Some(agent.mode.clone());
        record.narrowing = shoal_store::narrowings::narrowing_keys(&agent.narrowing);
    });
    let space = shoal_store::executions::get(&tx.state(), execution)
        .map(|recorded| recorded.space_id.clone());
    if let Some(space) = space {
        records
            .spaces()
            .record_space_mode(tx, &space, &agent.mode, &agent.narrowing)?;
        if let (Change::Tracking(_), Some(opened)) = (&change, agent.new_session) {
            crate::first_turns::opened(tx, &space, opened);
        }
    }
    Ok(change.follow_ups())
}

#[cfg(test)]
mod tests;
