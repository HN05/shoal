use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::agent::Agent;
use shoal_store::tree::{OwnAgents, TrackedAgents};

use super::StandIn;
use crate::daemon::{Agents, SpaceAgent};

impl Agents for StandIn {
    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>> {
        let agents: Vec<_> = self.agents.lock().unwrap().iter().cloned().collect();
        Box::pin(async { Ok(OwnAgents::new(agents, [])) })
    }

    fn tracked_agents(&self) -> BoxFuture<'_, TrackedAgents> {
        let agents: Vec<_> = self.agents.lock().unwrap().iter().cloned().collect();
        Box::pin(async move { TrackedAgents::of(&agents) })
    }

    fn agent_of<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Option<Agent>> {
        Absent.agent_of(id)
    }

    fn space_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<SpaceAgent>> {
        let present = self.agents.lock().unwrap().contains(id);
        Box::pin(async move {
            Ok(SpaceAgent {
                done: false,
                present,
            })
        })
    }

    fn manual_sleep(&self, _: &SpaceId) -> bool {
        false
    }

    fn wakes_held<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Absent.wakes_held(id)
    }

    fn switch_before_wake<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Absent.switch_before_wake(id)
    }
}
