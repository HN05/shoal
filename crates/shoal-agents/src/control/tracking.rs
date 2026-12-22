use super::{Agents, Daemon, ExecutionId, FollowUps, SpaceId, TrackedAgent, log};
use crate::daemon::Records;
use shoal_store::Write;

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
