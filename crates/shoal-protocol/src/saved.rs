//! What a space saved for `shoal resume` when its agents and commands
//! stopped.
use shoal_ids::execution_ids::ExecutionId;
use std::{collections::BTreeSet, path::PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{agent::Agent, sessions::Origin, time::UnixTime};
use shoal_ids::space_ids::SpaceId;

/// What a space saved, in brief, as listings and pickers show it.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SavedSummary {
    pub space: SpaceId,
    /// The agent of each stopped agent and then each last session, `None`
    /// for one whose file cannot be read.
    pub agents: Vec<Option<Agent>>,
    /// How many stopped commands it saved.
    pub commands: usize,
    /// It saved stopped agents or commands, which are unfinished work; last
    /// sessions alone are not.
    pub unfinished: bool,
    /// Its stopped work waits for `shoal resume`.
    pub restorable: bool,
}

/// What `shoal stop` or overload protection saved for one workspace.
#[derive(Debug, Default, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Saved {
    /// The stopped agents, by execution ID.
    pub agents: Vec<SavedSession>,
    /// The last sessions of agents that exited, by execution ID.
    pub sessions: Vec<SavedSession>,
    /// The stopped commands, by execution ID.
    pub commands: Vec<SavedCommand>,
}

/// A stopped agent or the last session of one that exited.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SavedSession {
    pub id: ExecutionId,
    /// The file that keeps it, which its restore claims and consumes.
    pub path: PathBuf,
    /// Its agent, `None` once a restore consumed it or when its file cannot
    /// be read.
    pub agent: Option<Agent>,
    /// When it stopped, when known.
    pub stopped_at: Option<UnixTime>,
    /// Why it stopped, when known.
    pub cause: Option<crate::agent_ends::EndCause>,
    /// It stopped between turns, with no work in flight, rather than
    /// during one.
    pub idle: bool,
    /// A live wrapper waits to restore it, which restores it only there.
    pub waits_in_wrapper: bool,
    /// Where it ran, when known, where a restore may run it again.
    pub origin: Option<Origin>,
}

/// A stopped command, which a restored agent of its workspace is told about.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SavedCommand {
    pub id: ExecutionId,
    /// The file that keeps it, which the restore that reports it consumes.
    pub path: PathBuf,
    pub argv: Vec<String>,
}

impl Saved {
    /// Keep only the agent, last session or command of execution `id`.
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

    /// The stopped agent or last session of execution `id`.
    pub fn session(&self, id: &ExecutionId) -> Option<&SavedSession> {
        (self.agents.iter().chain(&self.sessions)).find(|session| session.id == *id)
    }

    /// The agent of each stopped agent and then each last session, `None`
    /// for one consumed since the daemon read it.
    pub fn agent_names(&self) -> impl Iterator<Item = Option<&Agent>> {
        (self.agents.iter().chain(&self.sessions)).map(|session| session.agent.as_ref())
    }

    /// This work in brief, as the workspace `workspace` saved it.
    pub fn summary(&self, space: SpaceId) -> SavedSummary {
        SavedSummary {
            space,
            agents: self.agent_names().map(Option::<&Agent>::cloned).collect(),
            commands: self.commands.len(),
            unfinished: self.is_unfinished(),
            restorable: self.is_restorable(),
        }
    }

    /// Keep only the records of the executions `keep` selects.
    pub fn retain(&mut self, keep: impl Fn(&ExecutionId) -> bool) {
        self.agents.retain(|agent| keep(&agent.id));
        self.sessions.retain(|session| keep(&session.id));
        self.commands.retain(|command| keep(&command.id));
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty() && !self.is_unfinished()
    }

    /// Whether stopped agents or commands are unfinished work, which last
    /// sessions are not.
    pub fn is_unfinished(&self) -> bool {
        !(self.agents.is_empty() && self.commands.is_empty())
    }

    /// Whether stopped work waits for `shoal resume`, which an agent whose
    /// wrapper still waits to restore it does not.
    pub fn is_restorable(&self) -> bool {
        !self.commands.is_empty() || self.agents.iter().any(|agent| !agent.waits_in_wrapper)
    }

    /// The executions of the saved agents and last sessions.
    pub fn agent_ids(&self) -> impl Iterator<Item = &ExecutionId> {
        (self.agents.iter().chain(&self.sessions)).map(|session| &session.id)
    }

    /// The executions of the saved agents, last sessions and commands.
    pub fn execution_ids(&self) -> Vec<ExecutionId> {
        self.agents
            .iter()
            .chain(&self.sessions)
            .map(|session| session.id.clone())
            .chain(self.commands.iter().map(|command| command.id.clone()))
            .collect()
    }

    /// Drop agents whose wrapper is still waiting to restore them, which
    /// restore on their own and only through that wrapper.
    pub fn retain_unattended(&mut self) {
        self.agents.retain(|agent| !agent.waits_in_wrapper);
    }

    /// Whether an agent or last session restores outside a waiting wrapper,
    /// receiving the stopped commands; a wrapper's restore receives none.
    pub fn restores_outside_wrappers(&self) -> bool {
        (self.agents.iter().chain(&self.sessions)).any(|session| !session.waits_in_wrapper)
    }
}

#[cfg(test)]
mod tests;
