use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_schedule::stopping::{
    Running, RunningAgent, RunningDemo, RunningJob, RunningRun, StopOrder,
};
use std::collections::{HashMap, HashSet};

use crate::Agents;
use crate::daemon::Daemon;
use crate::log;
use crate::turns::Turn;

impl Agents {
    pub async fn stop_order(
        &self,
        daemon: &dyn Daemon,
        turns: &HashMap<ExecutionId, Turn>,
    ) -> StopOrder {
        let running = Running {
            jobs: self.running_jobs(daemon).await,
            runs: self.running_runs(),
            demos: self.running_demos(daemon).await,
            agents: self.stoppable_agents(daemon, turns).await,
            parents: self.space_parents().await,
            unreachable: self.unreachable_agent_spaces().await,
        };
        self.order_stops(daemon, running).await
    }

    async fn running_jobs(&self, daemon: &dyn Daemon) -> Vec<RunningJob> {
        daemon.jobs().running_jobs().await.unwrap_or_else(|error| {
            log!("CI jobs unavailable to the stop order: {error:#}");
            Vec::new()
        })
    }

    fn running_runs(&self) -> Vec<RunningRun> {
        (self.agent_queue.running_measured().into_iter())
            .map(|run| RunningRun {
                id: run.id,
                space: run.space,
                running_for: run.running_for,
                paused: run.pause.paused(),
            })
            .collect()
    }

    async fn running_demos(&self, daemon: &dyn Daemon) -> Vec<RunningDemo> {
        daemon
            .demos()
            .running_demos()
            .await
            .unwrap_or_else(|error| {
                log!("demos unavailable to the stop order: {error:#}");
                Vec::new()
            })
    }

    async fn stoppable_agents(
        &self,
        daemon: &dyn Daemon,
        turns: &HashMap<ExecutionId, Turn>,
    ) -> Vec<RunningAgent> {
        let light = self.light(daemon).await.unwrap_or_else(|error| {
            log!("agent weights unavailable to the stop order: {error:#}");
            Default::default()
        });
        let interactions = self.interactions();
        let mut running: Vec<RunningAgent> = self
            .executions
            .with_agents(|agents| {
                (agents.iter())
                    .filter(|(_, agent)| agent.running())
                    .map(|(id, agent)| RunningAgent {
                        execution: id.clone(),
                        space: agent.workspace_id.clone(),
                        light: light.execution(id),
                        running_for: agent.started.elapsed(),
                        interacted_at: interactions.get(&agent.workspace_id).copied(),
                        idle_since: (turns.get(id))
                            .filter(|turn| turn.idle())
                            .map(|turn| turn.since),
                        memory_bytes: None,
                    })
                    .collect()
            })
            .await;
        for agent in &mut running {
            agent.memory_bytes = agent_memory(daemon, &agent.space);
        }
        running
    }

    async fn unreachable_agent_spaces(&self) -> HashSet<SpaceId> {
        let state = self.store.state();
        let stopped = crate::control::stops::all(&state);
        let recorded = crate::executions::agent_executions(&state)
            .map(|executions| {
                (executions.into_iter())
                    .filter(|execution| !stopped.contains_key(&execution.id))
                    .map(|execution| (execution.id, execution.space_id))
                    .collect::<Vec<(ExecutionId, SpaceId)>>()
            })
            .unwrap_or_else(|error| {
                log!("agent records unavailable to the stop order: {error:#}");
                Vec::new()
            });
        let connected: HashSet<ExecutionId> = (self.executions)
            .with_agents(|agents| agents.keys().cloned().collect())
            .await;
        (recorded.into_iter())
            .filter(|(execution, _)| !connected.contains(execution))
            .map(|(_, space)| space)
            .collect()
    }

    async fn space_parents(&self) -> HashMap<SpaceId, SpaceId> {
        let records = self.records.clone();
        (self
            .store
            .read(move |db| Ok(records.spaces().parent_ids(db.state()))))
        .await
        .unwrap_or_else(|error| {
            log!("space tree unavailable to the stop order: {error:#}");
            HashMap::new()
        })
    }
}

pub fn agent_memory(daemon: &dyn Daemon, space: &SpaceId) -> Option<u64> {
    let usage = daemon.spaces().workspace_usage(space)?;
    Some(usage.agent_memory_bytes())
}

#[cfg(test)]
mod tests;
