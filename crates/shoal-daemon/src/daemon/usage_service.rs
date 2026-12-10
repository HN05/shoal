//! What usage needs of the rest of the daemon, which [`Manager`] gives it,
//! and what the agents ask of usage.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, repository_ids::RepositoryId,
    space_ids::SpaceId,
};
use shoal_protocol::{
    agent::Agent,
    hub::Machine,
    integrations::IntegrationKind,
    model::{Repository, Space},
    space_names::SpaceSelector,
    time::UnixTime,
    transcripts::SpaceSessions,
};
use shoal_usage::daemon::{Daemon, Machines, Repositories, Settings, Spaces};

use super::Manager;

impl Daemon for Manager {
    fn spaces(&self) -> &dyn Spaces {
        self
    }

    fn settings(&self) -> &dyn Settings {
        self
    }

    fn repositories(&self) -> &dyn Repositories {
        self
    }

    fn machines(&self) -> &dyn Machines {
        self
    }
}

impl Spaces for Manager {
    fn present_spaces(&self) -> BoxFuture<'_, Result<Vec<SpaceId>>> {
        Box::pin(async move {
            let spaces = self.spaces.present_spaces(self).await?;
            Ok(spaces.into_iter().map(|space| space.id).collect())
        })
    }

    fn find_space<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<Option<Space>>> {
        Box::pin(self.spaces.find_space(id))
    }

    fn space_sessions<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<SpaceSessions>> {
        Box::pin(async move {
            (self.spaces)
                .space_sessions(self, &SpaceSelector::id(id))
                .await
        })
    }
}

impl Settings for Manager {
    fn integration<'a>(
        &'a self,
        space: &'a Space,
        agent: &'a Agent,
    ) -> BoxFuture<'a, Result<IntegrationKind>> {
        Box::pin(async move {
            let settings = self.repositories.space_settings(self, space).await?;
            Ok(settings.integration(agent))
        })
    }
}

impl Repositories for Manager {
    fn repository<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Repository>> {
        Box::pin(self.repositories.repository(id))
    }
}

impl Machines for Manager {
    fn this_machine(&self) -> BoxFuture<'_, Result<Option<Machine>>> {
        Box::pin(self.hub.this_machine(self))
    }
}

impl shoal_agents::daemon::Usage for Manager {
    fn record_turn(&self, space: &SpaceId, execution: Option<&ExecutionId>, ended: UnixTime) {
        (self.usage).turn_ended(space.clone(), execution.cloned(), ended);
    }

    fn record_exit(
        &self,
        space: &SpaceId,
        execution: &ExecutionId,
        ran: Option<(&Agent, &AgentSessionId)>,
    ) {
        let ran = ran.map(|(agent, session)| (agent.clone(), session.clone()));
        (self.usage).exited(space.clone(), execution.clone(), ran);
    }
}
