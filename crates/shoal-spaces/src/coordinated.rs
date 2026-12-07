//! Spaces whose coordinator does their work: those without an agent of their
//! own. Shoal cannot tell which such space a coordinator's subagent works
//! in, so each counts as its coordinator's work. See
//! `docs/design/spaces.md`.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::daemon::Records;
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Read;

use super::tree::{self, OwnAgents, Receiver, TrackedAgents};
use crate::{model::Space, state::AgentState};

impl Spaces {
    pub async fn load_coordinator_states(
        &self,
        daemon: &dyn Daemon,
        spaces: &mut [Space],
    ) -> Result<()> {
        let (agents, own) = (
            self.tracked_agents(daemon).await,
            daemon.executions().own_agents().await?,
        );
        let workspaces = || spaces.iter().filter(|space| space.worktree().is_some());
        let ids: Vec<SpaceId> = workspaces().map(|space| space.id.clone()).collect();
        let records = self.records.clone();
        let states = self
            .store
            .read(move |db| {
                ids.iter()
                    .map(|id| coordinator_state(db, &*records, id, &own, &agents))
                    .collect::<Result<Vec<_>>>()
            })
            .await?;
        let workspaces = spaces.iter_mut().filter(|space| space.worktree().is_some());
        for (space, state) in workspaces.zip(states) {
            space.coordinator_state = state;
        }
        Ok(())
    }

    /// Counts the agent in any turn state, since its subagents may work on
    /// past its turn. A coordinator above on another machine counts too,
    /// whatever that machine's link, as the hub lists it. While the hub
    /// cannot be asked, a space with a parent elsewhere counts as worked on,
    /// so cleanup never takes it unknowing.
    pub async fn coordinator_runs(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<bool> {
        let (agents, own) = (
            self.tracked_agents(daemon).await,
            daemon.executions().own_agents().await?,
        );
        let owned = id.to_owned();
        let working = self
            .store
            .read(move |db| {
                Ok(match working_coordinator(db, &owned, &own, &agents)? {
                    Working::Here(coordinator) => {
                        Some(tree::agent_runs(db, &coordinator, &agents)?)
                    }
                    Working::Above => None,
                    Working::Own => Some(false),
                })
            })
            .await?;
        match working {
            Some(runs) => Ok(runs),
            None => Ok(daemon.hub().coordinator_elsewhere(id).await),
        }
    }
}

fn coordinator_state(
    db: &Read<'_>,
    records: &dyn Records,
    id: &SpaceId,
    own: &OwnAgents,
    agents: &TrackedAgents,
) -> Result<Option<AgentState>> {
    let Working::Here(coordinator) = working_coordinator(db, id, own, agents)? else {
        return Ok(None);
    };
    let agent = records.turns().agent_record(db, &coordinator)?;
    Ok(agent.state.map(|status| status.state))
}

enum Working {
    Own,
    /// The nearest party above here: a space with an agent, or space 0,
    /// whose agent never runs.
    Here(SpaceId),
    /// The tree goes on on another machine first, where one above may
    /// have an agent.
    Above,
}

/// The coordinator works while the space, which `own` may list, has no
/// agent of its own.
fn working_coordinator(
    db: &Connection,
    id: &SpaceId,
    own: &OwnAgents,
    agents: &TrackedAgents,
) -> Result<Working> {
    if !shoal_store::exists(db, "SELECT 1 FROM spaces WHERE id=?1", [id])?
        || tree::has_own(db, id, own)?
    {
        return Ok(Working::Own);
    }
    Ok(match tree::receiver_above(db, id, agents)? {
        Receiver::Here(coordinator) => Working::Here(coordinator),
        Receiver::Elsewhere(_) => Working::Above,
    })
}

#[cfg(test)]
mod tests;
