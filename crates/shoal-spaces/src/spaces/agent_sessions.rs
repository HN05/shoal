//! Which spaces have an agent session to attach to: where this machine's
//! terminal hosts keep them, or an agent served over ACP, whose
//! conversation an attach shows.
use crate::Spaces;
use crate::daemon::Daemon;
use std::collections::{HashMap, HashSet};

use shoal_core::agents::{Launch, agent_integration};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{agent::Agent, model::RunningAgent};

use crate::{config::Effective, log, model::Space};

impl Spaces {
    /// Counts the places their connected agents were recorded in, including
    /// one Shoal stopped whose wrapper waits to restore it, which attaching
    /// resumes, and those Shoal created for them, such as a session left at
    /// its shell after a failed launch, and the spaces whose agent runs over
    /// ACP. A record the daemon cannot read counts as no session.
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

    /// Those of `spaces` whose agent of `agents` runs over ACP, which an
    /// attach shows the conversation of.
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

    /// The settings of those of `spaces` that `owners` names, which say
    /// which hosts to ask and how their agents launch. A space whose
    /// settings cannot be read is left out.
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

/// The connected agents of `agents` that run in no place, with their
/// spaces.
fn placeless_agents(agents: &[RunningAgent]) -> Vec<(&SpaceId, &Agent)> {
    (agents.iter())
        .filter(|agent| agent.origin.is_none())
        .filter_map(|agent| Some((&agent.space_id, agent.agent.as_ref()?)))
        .collect()
}

/// The spaces of `agents` whose connected agent runs in no place and over
/// ACP, as the `settings` of its space say. A space without settings is
/// left out.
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
