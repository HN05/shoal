//! The agents the daemon tracks and the messages queued for them, as links
//! deliver items' activity beside them.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::alerts::Unread;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_links::daemon::{Agents, Messages, SpaceAgent};
use shoal_store::tree::{OwnAgents, TrackedAgents};

use crate::{
    agent::Agent,
    daemon::{Manager, alerts::Alert},
    model::Space,
};

impl Agents for Manager {
    fn own_agents(&self) -> BoxFuture<'_, Result<OwnAgents>> {
        Box::pin(self.agents.own_agents())
    }

    fn tracked_agents(&self) -> BoxFuture<'_, TrackedAgents> {
        Box::pin(self.spaces.tracked_agents(self))
    }

    fn agent_of<'a>(&'a self, id: &'a ExecutionId) -> BoxFuture<'a, Option<Agent>> {
        Box::pin(self.agents.agent_name(id))
    }

    fn space_agent<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<SpaceAgent>> {
        Box::pin(Manager::issue_agent(self, id))
    }

    fn manual_sleep(&self, id: &SpaceId) -> bool {
        shoal_agents::idle_wakes::sleep::manual(&self.store.state(), id)
    }

    fn wakes_held<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Box::pin(self.agents.wakes_held(id))
    }

    fn switch_before_wake<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.agents.switch_before_wake(self, id))
    }
}

impl Messages for Manager {
    fn unread_messages<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Unread>> {
        Box::pin(self.agents.unread_messages(id))
    }

    fn deliverable_messages<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Vec<Alert>>> {
        Box::pin(self.agents.deliverable_messages(self, space))
    }

    fn settled_messages<'a>(
        &'a self,
        space: &'a Space,
        messages: Vec<Alert>,
    ) -> BoxFuture<'a, Result<Vec<Alert>>> {
        Box::pin(self.agents.settled_messages(self, space, messages))
    }
}
