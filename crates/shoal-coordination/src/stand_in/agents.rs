use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::space_ids::SpaceId;
use shoal_store::tree::{OwnAgents, TrackedAgents};

use super::Recorded;
use crate::daemon::Agents;

impl Agents for Recorded {
    fn tracked_agents(&self) -> BoxFuture<'_, TrackedAgents> {
        let agents: Vec<_> = self.0.agents.lock().unwrap().iter().cloned().collect();
        Box::pin(async move { TrackedAgents::of(&agents) })
    }

    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>> {
        let agents = self.0.agents.lock().unwrap().clone();
        Box::pin(async { Ok(OwnAgents::new(agents, [])) })
    }

    fn takes_first_turn<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }
}
