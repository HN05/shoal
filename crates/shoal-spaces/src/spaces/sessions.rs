//! A space's agent and the sessions its agents reported, whose files
//! clients find. The daemon never reads them.
use crate::Spaces;
use crate::daemon::{Daemon, Records};
use crate::execution::recovery::{
    Carried, Saved, SavedEntry, SavedExt as _, SavedKind, SavedValue,
};
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use std::collections::BTreeSet;

use anyhow::Result;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::{agent::Agent, model::Space, sessions::Origin, state::ExecutionState};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transcripts::{ReportedSession, SpaceSessions};

/// Its tool, the session it reported last, the execution it ran as and
/// where it ran.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Leaving {
    pub agent: Agent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSessionId>,
    pub execution: ExecutionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

impl Spaces {
    /// With the tools the space's settings give them and the environments
    /// its repository's agents ran with.
    pub async fn space_sessions(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<SpaceSessions> {
        let space = self.space(selector).await?;
        let sessions = self.reported_sessions(&space.id).await?;
        let settings = daemon.settings().space_settings(&space).await?;
        let integrations = sessions
            .iter()
            .map(|reported| {
                (
                    reported.agent.clone(),
                    settings.integration(&reported.agent),
                )
            })
            .collect();
        Ok(SpaceSessions {
            sessions,
            integrations,
            environments: match space.repository_id.as_ref() {
                Some(repository) => daemon.agents().agent_environments(repository).await?,
                None => Vec::new(),
            },
        })
    }

    /// Named as `--agent` names it: the one its execution runs, else the one
    /// it saved last, stopped or as a last session, else the one its queued
    /// launch starts. None for a space whose saved sessions were discarded
    /// and that waits for no launch.
    pub async fn agent_of(&self, id: &SpaceId) -> Result<Option<Agent>> {
        let (space, records) = (id.to_owned(), self.records.clone());
        let stored = (self.store)
            .read(move |tx| stored_agents(tx, &*records, &space))
            .await?;
        Ok(stored.agent())
    }

    /// What the space saved: its stopped agents, last sessions and stopped
    /// commands, as the store keeps them.
    pub async fn saved_entries(&self, id: &SpaceId) -> Result<Vec<SavedEntry>> {
        let (space, records) = (id.to_owned(), self.records.clone());
        (self.store)
            .read(move |db| records.saved().of_space(db, &space))
            .await
    }

    /// The session the running agent `execution` continues, with how its
    /// space changed since the agent that reported it ran.
    pub async fn continued(&self, execution: &ExecutionId) -> Result<Carried> {
        let (records, execution) = (self.records.clone(), execution.clone());
        (self.store)
            .read(move |db| records.saved().continued(db, &execution))
            .await
    }

    /// What the space saved, as listings and restores read it.
    pub async fn saved(&self, id: &SpaceId) -> Result<Saved> {
        Ok(Saved::of_entries(&self.saved_entries(id).await?))
    }

    /// Each once, those running now first: the session each agent execution
    /// last reported, then those of its stopped agents and last sessions,
    /// each with the session a handoff made it continue from.
    pub async fn reported_sessions(&self, id: &SpaceId) -> Result<Vec<ReportedSession>> {
        let mut sessions = self.execution_sessions(id).await?;
        let saved = self.saved_entries(id).await?;
        sessions.extend(saved_sessions(&saved));
        let space = id.to_owned();
        let mut handed_over = (self.store)
            .read(move |db| crate::store::agent_handoffs::continued_from(db, &space))
            .await?;
        let mut seen = BTreeSet::new();
        Ok(sessions
            .into_iter()
            .filter(|reported| seen.insert(reported.session.clone()))
            .map(|reported| ReportedSession {
                continued_from: handed_over.remove(&reported.session),
                ..reported
            })
            .collect())
    }

    /// Those that run their agent first.
    async fn execution_sessions(&self, id: &SpaceId) -> Result<Vec<ReportedSession>> {
        let mut executions = self.workspace_executions(id).await?;
        executions.sort_by_key(|execution| !runs_agent(execution));
        let records = self.records.clone();
        (self.store)
            .read(move |db| {
                let mut sessions = Vec::new();
                for execution in executions {
                    let continued = records.saved().continued(db, &execution.id)?;
                    let (Some(session), Some(agent)) = (continued.session, execution.agent.clone())
                    else {
                        continue;
                    };
                    sessions.push(ReportedSession {
                        session,
                        current: runs_agent(&execution),
                        agent,
                        execution: Some(execution.id),
                        continued_from: None,
                    });
                }
                Ok(sessions)
            })
            .await
    }
}

/// The one its execution runs, the one it saved last and the one its queued
/// launch starts.
pub struct StoredAgents {
    running: Option<Agent>,
    saved: Option<Agent>,
    queued: Option<Agent>,
}

impl StoredAgents {
    /// [`Spaces::agent_of`] from what the store records.
    pub fn agent(self) -> Option<Agent> {
        let agent = (self.running).or(self.saved).or(self.queued);
        agent.map(|agent| agent.normalized())
    }
}

pub fn stored_agents(db: &Connection, records: &dyn Records, id: &SpaceId) -> Result<StoredAgents> {
    Ok(StoredAgents {
        running: crate::executions::newest_agent(db, id)?,
        saved: newest_saved_agent(&records.saved().of_space(db, id)?),
        queued: records.queue().queued_agent(db, id)?,
    })
}

/// The agent of the newest stopped agent `saved` keeps, else of its newest
/// last session.
fn newest_saved_agent(saved: &[SavedEntry]) -> Option<Agent> {
    let newest = |kind| {
        (saved.iter())
            .filter(|entry| entry.kind() == kind)
            .max_by_key(|entry| entry.saved_at)
    };
    let newest = newest(SavedKind::Stopped).or_else(|| newest(SavedKind::LastSession));
    newest.and_then(|entry| entry.agent().cloned())
}

/// With the agent its records name.
pub fn with_agents(recorded: Vec<(Space, StoredAgents)>) -> Vec<Space> {
    (recorded.into_iter())
        .map(|(space, stored)| with_agent(space, stored))
        .collect()
}

/// With the agent its records name.
pub(crate) fn with_agent(mut space: Space, stored: StoredAgents) -> Space {
    space.agent = stored.agent();
    space
}

/// With its session, the execution it ran as and where it ran: the newest
/// stopped agent `saved` keeps, else its newest last session.
pub fn newest_saved(saved: &[SavedEntry]) -> Option<Leaving> {
    let newest = |kind| {
        (saved.iter())
            .filter(|entry| entry.kind() == kind)
            .max_by_key(|entry| entry.saved_at)
    };
    let newest = newest(SavedKind::Stopped).or_else(|| newest(SavedKind::LastSession))?;
    match &newest.value {
        SavedValue::Stopped(record) => Some(Leaving {
            agent: record.agent.clone(),
            session: record.session.clone(),
            execution: newest.execution.clone(),
            origin: record.origin.clone(),
        }),
        SavedValue::LastSession(last) => Some(Leaving {
            agent: last.agent.clone(),
            session: last.session.clone(),
            execution: last.execution.clone(),
            origin: last.origin.clone(),
        }),
        SavedValue::Command(_) => None,
    }
}

/// The sessions of the stopped agents and then the last sessions `saved`
/// keeps.
fn saved_sessions(saved: &[SavedEntry]) -> Vec<ReportedSession> {
    (saved.iter())
        .filter_map(|entry| {
            let (agent, session) = match &entry.value {
                SavedValue::Stopped(record) => (&record.agent, record.session.clone()?),
                SavedValue::LastSession(last) => (&last.agent, last.session.clone()?),
                SavedValue::Command(_) => return None,
            };
            Some(ReportedSession {
                agent: agent.clone(),
                session,
                execution: Some(entry.execution.clone()),
                current: false,
                continued_from: None,
            })
        })
        .collect()
}

fn runs_agent(execution: &crate::model::Execution) -> bool {
    execution.state == ExecutionState::Running && execution.child.is_some()
}

#[cfg(test)]
mod tests;
