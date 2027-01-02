//! The daemon never reads the session files.
use crate::Spaces;
use crate::daemon::{Daemon, Records};
use crate::execution::recovery::{
    Carried, HandoffBrief, RestartBrief, Saved, SavedEntry, SavedExt as _, SavedKind, SavedValue,
};
use shoal_ids::{
    agent_session_ids::AgentSessionId, execution_ids::ExecutionId, space_ids::SpaceId,
};
use shoal_store::State;
use std::collections::BTreeSet;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{agent::Agent, config::modes::ModeName, model::Space, sessions::Origin};
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::transcripts::{ReportedSession, SpaceSessions};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Leaving {
    pub agent: Agent,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSessionId>,
    pub execution: ExecutionId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    /// What it ran with, which a fork of its session keeps.
    #[serde(default, flatten)]
    pub model: crate::agent::ModelChoice,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub untold: Option<Untold>,
    /// How its restart had it go on, which it did not begin yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restart: Option<RestartBrief>,
}

impl Leaving {
    /// It leaves a session, which the one that takes its place may fork.
    pub fn forks(&self) -> bool {
        (self.untold.as_ref()).is_none_or(|untold| untold.forks)
            && !(self.restart.as_ref()).is_some_and(|restart| restart.fresh)
    }
}

/// What an agent that leaves before it started was still to be told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct Untold {
    pub brief: HandoffBrief,
    /// It was to go on from a fork of its session, not to start a new one.
    pub forks: bool,
    /// The mode it was to start in.
    pub mode: ModeName,
}

impl Spaces {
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
            environments: match space.repository_id() {
                Some(repository) => daemon.agents().agent_environments(repository).await?,
                None => Vec::new(),
            },
        })
    }

    pub async fn agent_of(&self, id: &SpaceId) -> Result<Option<Agent>> {
        let stored = stored_agents(&self.store.state(), &*self.records, id)?;
        Ok(stored.agent())
    }

    /// The agent of the space `parent`, which the space below it may avoid;
    /// none for space 0.
    pub(crate) async fn agent_of_parent(&self, parent: &SpaceId) -> Result<Option<Agent>> {
        match parent.clone().unless_root() {
            Some(parent) => self.agent_of(&parent).await,
            None => Ok(None),
        }
    }

    pub async fn saved_entries(&self, id: &SpaceId) -> Result<Vec<SavedEntry>> {
        let (space, records) = (id.to_owned(), self.records.clone());
        Ok(records.saved().of_space(&self.store.state(), &space))
    }

    pub async fn continued(&self, execution: &ExecutionId) -> Result<Carried> {
        let (records, execution) = (self.records.clone(), execution.clone());
        Ok(records.saved().continued(&self.store.state(), &execution))
    }

    pub async fn saved(&self, id: &SpaceId) -> Result<Saved> {
        Ok(Saved::of_entries(&self.saved_entries(id).await?))
    }

    pub async fn reported_sessions(&self, id: &SpaceId) -> Result<Vec<ReportedSession>> {
        reported_sessions(&self.store.state(), &*self.records, id)
    }
}

pub fn reported_sessions(
    state: &State,
    records: &dyn Records,
    id: &SpaceId,
) -> Result<Vec<ReportedSession>> {
    let mut sessions = execution_sessions(state, records, id)?;
    sessions.extend(saved_sessions(&records.saved().of_space(state, id)));
    sessions.extend(records.saved().cleared_sessions(state, id));
    let mut handed_over = crate::store::agent_handoffs::continued_from(state, id);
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

fn execution_sessions(
    state: &State,
    records: &dyn Records,
    id: &SpaceId,
) -> Result<Vec<ReportedSession>> {
    let mut executions = crate::store::executions(state, id)?;
    executions.sort_by_key(|execution| !runs_agent(execution));
    let mut sessions = Vec::new();
    for execution in executions {
        let continued = records.saved().continued(state, &execution.id);
        let (Some(session), Some(agent)) = (continued.session, execution.agent.clone()) else {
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
}

pub struct StoredAgents {
    running: Option<Agent>,
    saved: Option<Agent>,
    queued: Option<Agent>,
}

impl StoredAgents {
    /// What says which agent the space `id` has, with what it `saved` and
    /// the agent `queued` to start there.
    pub fn of(state: &State, id: &SpaceId, saved: &[SavedEntry], queued: Option<Agent>) -> Self {
        Self {
            running: crate::executions::newest_agent(state, id),
            saved: newest_saved_agent(saved),
            queued,
        }
    }

    pub fn agent(self) -> Option<Agent> {
        let agent = (self.running).or(self.saved).or(self.queued);
        agent.map(|agent| agent.normalized())
    }
}

pub fn stored_agents(state: &State, records: &dyn Records, id: &SpaceId) -> Result<StoredAgents> {
    let saved = records.saved().of_space(state, id);
    let queued = records.queue().queued_agent(state, id);
    Ok(StoredAgents::of(state, id, &saved, queued))
}

fn newest_saved_agent(saved: &[SavedEntry]) -> Option<Agent> {
    let newest = |kind| {
        (saved.iter())
            .filter(|entry| entry.kind() == kind)
            .max_by_key(|entry| entry.saved_at)
    };
    let newest = newest(SavedKind::Stopped).or_else(|| newest(SavedKind::LastSession));
    newest.and_then(|entry| entry.agent().cloned())
}

pub fn with_agents(recorded: Vec<(Space, StoredAgents)>) -> Vec<Space> {
    (recorded.into_iter())
        .map(|(space, stored)| with_agent(space, stored))
        .collect()
}

pub(crate) fn with_agent(mut space: Space, stored: StoredAgents) -> Space {
    space.agent = stored.agent();
    space
}

pub fn newest_saved(saved: &[SavedEntry]) -> Option<Leaving> {
    let newest = |kind| {
        (saved.iter())
            .filter(|entry| entry.kind() == kind)
            .max_by_key(|entry| entry.saved_at)
    };
    let newest = newest(SavedKind::Stopped).or_else(|| newest(SavedKind::LastSession));
    newest.and_then(leaving)
}

pub fn saved_of(saved: &[SavedEntry], execution: &ExecutionId) -> Option<Leaving> {
    let saved =
        |kind| (saved.iter()).find(|entry| entry.kind() == kind && entry.execution == *execution);
    let saved = saved(SavedKind::LastSession).or_else(|| saved(SavedKind::Stopped));
    saved.and_then(leaving)
}

fn leaving(entry: &SavedEntry) -> Option<Leaving> {
    let (agent, origin, model, mode, carried) = match &entry.value {
        SavedValue::Stopped(record) => (
            &record.agent,
            &record.origin,
            &record.model,
            &record.mode,
            Carried::of_record(record),
        ),
        SavedValue::LastSession(last) => (
            &last.agent,
            &last.origin,
            &last.model,
            &last.mode,
            Carried::of_last_session(last),
        ),
        SavedValue::Command(_) => return None,
    };
    let forks = carried.converted;
    Some(Leaving {
        agent: agent.clone(),
        session: carried.session,
        execution: entry.execution.clone(),
        origin: origin.clone(),
        model: model.clone(),
        untold: carried.handoff.map(|brief| Untold {
            brief,
            forks,
            mode: mode.clone(),
        }),
        restart: carried.restart,
    })
}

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
    execution.state.connected() && execution.child.is_some()
}

#[cfg(test)]
mod tests;
