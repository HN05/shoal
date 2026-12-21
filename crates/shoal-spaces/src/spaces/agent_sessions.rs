use crate::Spaces;
use crate::daemon::Daemon;
use std::collections::{HashMap, HashSet};

use shoal_core::agents::{Launch, agent_integration};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{agent::Agent, model::RunningAgent};

use crate::{config::Effective, log, model::Space};

impl Spaces {
    /// Counts an agent Shoal stopped whose wrapper waits to restore it, which
    /// attaching resumes, and a session left at its shell after a failed
    /// launch. A record the daemon cannot read counts as no session.
    pub async fn session_spaces(&self, daemon: &dyn Daemon, spaces: &[Space]) -> HashSet<SpaceId> {
        let agents = (daemon.executions().running_agents().await).unwrap_or_else(|error| {
            log!("agents unreadable for their sessions: {error:#}");
            Vec::new()
        });
        let owned = (daemon.places().owned_places(None).await).unwrap_or_else(|error| {
            log!("places unreadable for their sessions: {error:#}");
            Vec::new()
        });
        let owned = owned.iter().map(|(space, origin)| (space, origin));
        let known = crate::terminal::known_sessions(&agents, owned);
        let place_owners = known.to_ask.iter().map(|(owner, _)| *owner).collect();
        let settings = self.settings_of(daemon, spaces, &place_owners).await;
        let mut owners = known.owners;
        owners.extend(crate::terminal::open_session_owners(&known.to_ask, &settings).await);
        owners.extend(self.conversation_spaces(daemon, spaces, &agents).await);
        owners
    }

    async fn conversation_spaces(
        &self,
        daemon: &dyn Daemon,
        spaces: &[Space],
        agents: &[RunningAgent],
    ) -> HashSet<SpaceId> {
        let owners = (placeless_agents(agents).into_iter())
            .map(|(space, _)| space)
            .collect();
        let settings = self.settings_of(daemon, spaces, &owners).await;
        served_over_acp(agents, &settings)
    }

    async fn settings_of(
        &self,
        daemon: &dyn Daemon,
        spaces: &[Space],
        owners: &HashSet<&SpaceId>,
    ) -> HashMap<SpaceId, Effective> {
        let mut settings = HashMap::new();
        for space in spaces.iter().filter(|space| owners.contains(&space.id)) {
            if let Ok(resolved) = daemon.settings().space_settings(space).await {
                settings.insert(space.id.clone(), resolved);
            }
        }
        settings
    }
}

fn placeless_agents(agents: &[RunningAgent]) -> Vec<(&SpaceId, &Agent)> {
    (agents.iter())
        .filter(|agent| agent.origin.is_none())
        .filter_map(|agent| Some((&agent.space_id, agent.agent.as_ref()?)))
        .collect()
}

fn served_over_acp(
    agents: &[RunningAgent],
    settings: &HashMap<SpaceId, Effective>,
) -> HashSet<SpaceId> {
    (placeless_agents(agents).into_iter())
        .filter(|(space, agent)| {
            settings.get(*space).is_some_and(|settings| {
                matches!(agent_integration(settings, agent).launch(), Launch::Acp)
            })
        })
        .map(|(space, _)| space.clone())
        .collect()
}

#[cfg(test)]
mod tests;
