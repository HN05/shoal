use shoal_ids::execution_ids::ExecutionId;
use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{agent::Agent, sessions::Origin, time::UnixTime};
use shoal_ids::space_ids::SpaceId;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SavedSummary {
    pub space: SpaceId,
    pub agents: Vec<Option<Agent>>,
    pub commands: usize,
    pub unfinished: bool,
    pub restorable: bool,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Saved {
    pub agents: Vec<SavedSession>,
    pub sessions: Vec<SavedSession>,
    pub commands: Vec<SavedCommand>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SavedSession {
    pub id: ExecutionId,
    pub agent: Option<Agent>,
    pub stopped_at: Option<UnixTime>,
    pub cause: Option<crate::agent_ends::EndCause>,
    pub idle: bool,
    pub waits_in_wrapper: bool,
    pub origin: Option<Origin>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ClaimedSaved {
    pub agent: crate::executions::LastSession,
    pub commands: Vec<SavedCommand>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SavedCommand {
    pub id: ExecutionId,
    pub argv: Vec<String>,
}

impl Saved {
    pub fn retain_execution(&mut self, id: &ExecutionId) {
        self.retain(|execution| execution == id);
    }

    /// Keep only what a restore of the executions `ids` takes: their
    /// stopped agents and last sessions, with every stopped command, which
    /// they receive, or without any, only their commands.
    pub fn retain_restoring(&mut self, ids: &BTreeSet<ExecutionId>) {
        let selected = |session: &SavedSession| ids.contains(&session.id);
        self.agents.retain(selected);
        self.sessions.retain(selected);
        if self.agents.is_empty() && self.sessions.is_empty() {
            self.commands.retain(|command| ids.contains(&command.id));
        }
    }

    pub fn session(&self, id: &ExecutionId) -> Option<&SavedSession> {
        (self.agents.iter().chain(&self.sessions)).find(|session| session.id == *id)
    }

    /// The agent of each stopped agent and then each last session, `None`
    /// for one consumed since the daemon read it.
    pub fn agent_names(&self) -> impl Iterator<Item = Option<&Agent>> {
        (self.agents.iter().chain(&self.sessions)).map(|session| session.agent.as_ref())
    }

    pub fn summary(&self, space: SpaceId) -> SavedSummary {
        SavedSummary {
            space,
            agents: self.agent_names().map(Option::<&Agent>::cloned).collect(),
            commands: self.commands.len(),
            unfinished: self.is_unfinished(),
            restorable: self.is_restorable(),
        }
    }

    pub fn retain(&mut self, keep: impl Fn(&ExecutionId) -> bool) {
        self.agents.retain(|agent| keep(&agent.id));
        self.sessions.retain(|session| keep(&session.id));
        self.commands.retain(|command| keep(&command.id));
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty() && !self.is_unfinished()
    }

    pub fn is_unfinished(&self) -> bool {
        !(self.agents.is_empty() && self.commands.is_empty())
    }

    pub fn is_restorable(&self) -> bool {
        !self.commands.is_empty() || self.agents.iter().any(|agent| !agent.waits_in_wrapper)
    }

    pub fn agent_ids(&self) -> impl Iterator<Item = &ExecutionId> {
        (self.agents.iter().chain(&self.sessions)).map(|session| &session.id)
    }

    pub fn execution_ids(&self) -> Vec<ExecutionId> {
        self.agents
            .iter()
            .chain(&self.sessions)
            .map(|session| session.id.clone())
            .chain(self.commands.iter().map(|command| command.id.clone()))
            .collect()
    }

    pub fn retain_unattended(&mut self) {
        self.agents.retain(|agent| !agent.waits_in_wrapper);
    }

    pub fn restores_outside_wrappers(&self) -> bool {
        (self.agents.iter().chain(&self.sessions)).any(|session| !session.waits_in_wrapper)
    }

    /// Whether a restore of these starts an agent in a terminal place: one
    /// that no wrapper waits to restore and that does not `run_detached`.
    pub fn restores_in_places(&self, runs_detached: impl Fn(&Agent) -> bool) -> bool {
        (self.agents.iter().chain(&self.sessions)).any(|session| {
            !session.waits_in_wrapper && !session.agent.as_ref().is_some_and(&runs_detached)
        })
    }
}

#[cfg(test)]
mod tests;
