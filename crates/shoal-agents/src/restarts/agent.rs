use anyhow::Result;
use shoal_ids::execution_ids::ExecutionId;
use shoal_selectors::Selector;

use crate::Agents;
use crate::agent::Agent;
use crate::control::RestartWaits;
use crate::model::RestartOutcome;
use crate::model::RestartWait;
use crate::model::RunningAgent;
use crate::model::Space;
use shoal_terminal::sessions::Origin;

impl Agents {
    pub async fn restartable_agent(
        &self,
        space: &Space,
        wanted: Option<&Agent>,
        fresh: bool,
    ) -> Result<Result<(Agent, ExecutionId), RestartOutcome>> {
        let agents = self.running_agents().await?;
        let running = match chosen(space, agents, wanted) {
            Ok(running) => running,
            Err(reason) => {
                let agent = wanted.cloned();
                return Ok(Err(RestartOutcome::Absent { agent, reason }));
            }
        };
        Ok(restartable(space, &running, fresh)
            .map(|agent| (agent, running.execution))
            .map_err(|reason| skipped(running.agent, reason)))
    }
}

/// A connected agent comes before an execution whose wrapper is gone, which may
/// run any agent.
fn chosen(
    space: &Space,
    agents: Vec<RunningAgent>,
    wanted: Option<&Agent>,
) -> Result<RunningAgent, String> {
    let (stopped, live): (Vec<_>, Vec<_>) = (agents.into_iter())
        .filter(|agent| agent.space_id == space.id)
        .partition(|agent| agent.stopped.is_some());
    let found = (live.iter().find(|agent| agent.agent.is_some())).or(live.first());
    match found {
        Some(found) if runs_wanted(found, wanted) => Ok(found.clone()),
        Some(_) => Err(none_runs(wanted)),
        None => Err(absent_reason(space, &stopped, wanted)),
    }
}

/// An execution whose wrapper is gone may run any agent.
fn runs_wanted(running: &RunningAgent, wanted: Option<&Agent>) -> bool {
    match (&running.agent, wanted) {
        (Some(agent), Some(wanted)) => agent == wanted,
        _ => true,
    }
}

pub fn outcome(agent: Agent, restarted: Result<Option<Origin>>) -> Result<RestartOutcome> {
    match restarted {
        Ok(place) => Ok(RestartOutcome::Restarted { agent, place }),
        Err(error) => match error.downcast::<RestartWaits>() {
            Ok(RestartWaits(issue)) => Ok(RestartOutcome::Waits {
                agent,
                waits: RestartWait::Processes { issue },
            }),
            Err(error) => Err(error),
        },
    }
}

fn skipped(agent: Option<Agent>, reason: String) -> RestartOutcome {
    RestartOutcome::Skipped { agent, reason }
}

fn absent_reason(space: &Space, stopped: &[RunningAgent], wanted: Option<&Agent>) -> String {
    (stopped.iter())
        .filter(|agent| runs_wanted(agent, wanted))
        .find_map(|agent| stopped_reason(space, agent))
        .unwrap_or_else(|| none_runs(wanted))
}

fn none_runs(wanted: Option<&Agent>) -> String {
    match wanted {
        Some(wanted) => format!("no {wanted} agent runs there"),
        None => "no agent runs there".into(),
    }
}

fn stopped_reason(space: &Space, running: &RunningAgent) -> Option<String> {
    let protection = running.stopped.as_ref()?;
    let agent = (running.agent.as_ref())
        .map(|agent| agent.name())
        .unwrap_or("its agent");
    Some(format!(
        "{agent} is stopped ({}) and resumes once {}; restore it now with shoal queue start {}",
        protection.cause,
        protection.wakes(),
        Selector::from(space.number)
    ))
}

fn restartable(space: &Space, running: &RunningAgent, fresh: bool) -> Result<Agent, String> {
    let manual = format!(
        "use shoal stop {0} and shoal resume {0}",
        Selector::from(space.number)
    );
    match &running.agent {
        None => Err(format!(
            "execution {} is disconnected; {manual}",
            running.execution
        )),
        Some(agent) if !running.restorable && !fresh => Err(format!(
            "{agent} has no command to resume its session; start a new session with --fresh, or {manual}"
        )),
        Some(agent) => Ok(agent.clone()),
    }
}

#[cfg(test)]
mod tests;
