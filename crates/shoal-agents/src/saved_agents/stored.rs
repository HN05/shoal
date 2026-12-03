//! The record each row of `saved_work` keeps, and how it becomes the agent's
//! record or last session that a restore reads.
use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent::{Agent, ModelChoice};
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::config::{modes::ModeName, permissions::PermissionsConfig};
use shoal_protocol::executions::{Copied, HandoffBrief, LastSession, Record, Stage, Stop};
use shoal_protocol::processes::Identity;
use shoal_protocol::sessions::Origin;
use shoal_protocol::state::AgentState;
use shoal_protocol::time::UnixTime;

shoal_store::stored_record! {
    /// What an execution saved for `shoal resume`, besides its key, stage,
    /// restorer and claim.
    pub SavedWorkRecord(SavedDetails) in saved_work.record;
    schema = crate::migrations::SCHEMA;
    samples = tests::samples();
}

/// What an execution saved: an agent, stopped or as a last session, or a
/// stopped command.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedDetails {
    Agent(Box<AgentDetails>),
    Command {
        argv: Vec<String>,
        saved_at: UnixTime,
    },
}

impl SavedDetails {
    /// When it was saved, which is when its agent or command stopped.
    pub fn saved_at(&self) -> UnixTime {
        match self {
            Self::Agent(agent) => agent.saved_at,
            Self::Command { saved_at, .. } => *saved_at,
        }
    }
}

/// A saved agent: what its restore runs it with and is told, where it ran,
/// and what brings it back besides `shoal resume`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AgentDetails {
    pub agent: Agent,
    #[serde(default, skip_serializing_if = "ModelChoice::is_empty")]
    pub model: ModelChoice,
    pub mode: ModeName,
    #[serde(default, skip_serializing_if = "PermissionsConfig::is_empty")]
    pub narrowing: PermissionsConfig,
    pub saved_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<EndCause>,
    /// It is the last session of an agent that exited on its own, which no
    /// stop ended.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exited: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<AgentSessionId>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub moved: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copied: Option<Copied>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub converted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<HandoffBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<AgentState>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_load: bool,
    /// The wrapper that waits to restore it, while its restorer is that
    /// wrapper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<Identity>,
    /// The variables of its terminal host, which a restore the agent queue
    /// starts runs with, while its restorer is the queue.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub environment: BTreeMap<String, String>,
}

impl AgentDetails {
    /// The stopped agent `record`, saved `at`.
    pub fn of_record(record: Record, at: UnixTime) -> Self {
        Self {
            agent: record.agent,
            model: record.model,
            mode: record.mode,
            narrowing: record.narrowing,
            saved_at: at,
            cause: record.cause,
            exited: false,
            origin: record.origin,
            session: record.session,
            moved: record.moved,
            copied: record.copied,
            converted: record.converted,
            handoff: record.handoff,
            turn: record.turn,
            for_load: record.for_load,
            waiting: record.waiting,
            environment: BTreeMap::new(),
        }
    }

    /// The last session `last`, saved `at` unless its stop says when.
    pub fn of_last_session(last: LastSession, at: UnixTime) -> Self {
        let (exited, cause, saved_at) = match last.stop {
            Some(stop) => (false, stop.cause, stop.at.unwrap_or(at)),
            None => (true, None, at),
        };
        Self {
            agent: last.agent,
            model: last.model,
            mode: last.mode,
            narrowing: last.narrowing,
            saved_at,
            cause,
            exited,
            origin: last.origin,
            session: last.session,
            moved: last.moved,
            copied: last.copied,
            converted: last.converted,
            handoff: last.handoff,
            turn: last.turn,
            for_load: false,
            waiting: None,
            environment: BTreeMap::new(),
        }
    }

    /// The record of this stopped agent at `stage`.
    pub fn record(&self, stage: Stage) -> Record {
        Record {
            agent: self.agent.clone(),
            cause: self.cause.clone(),
            stage: Some(stage),
            origin: self.origin.clone(),
            waiting: self.waiting.clone(),
            session: self.session.clone(),
            moved: self.moved,
            copied: self.copied,
            converted: self.converted,
            handoff: self.handoff.clone(),
            turn: self.turn,
            model: self.model.clone(),
            mode: self.mode.clone(),
            narrowing: self.narrowing,
            for_load: self.for_load,
        }
    }

    /// This agent as the last session of `execution`, which keeps its
    /// stop unless it exited on its own.
    pub fn last_session(&self, execution: ExecutionId) -> LastSession {
        LastSession {
            execution,
            agent: self.agent.clone(),
            session: self.session.clone(),
            moved: self.moved,
            copied: self.copied,
            converted: self.converted,
            handoff: self.handoff.clone(),
            origin: self.origin.clone(),
            stop: (!self.exited).then(|| Stop {
                cause: self.cause.clone(),
                at: Some(self.saved_at),
            }),
            turn: self.turn,
            model: self.model.clone(),
            mode: self.mode.clone(),
            narrowing: self.narrowing,
        }
    }

    /// This save over the `earlier` one of the same agent: a later save
    /// without a field, such as shutdown racing an overload stop, keeps the
    /// value saved first.
    pub fn over(self, earlier: &Self) -> Self {
        Self {
            cause: self.cause.or_else(|| earlier.cause.clone()),
            origin: self.origin.or_else(|| earlier.origin.clone()),
            waiting: self.waiting.or_else(|| earlier.waiting.clone()),
            session: self.session.or_else(|| earlier.session.clone()),
            turn: self.turn.or(earlier.turn),
            for_load: self.for_load || earlier.for_load,
            environment: match self.environment.is_empty() {
                true => earlier.environment.clone(),
                false => self.environment,
            },
            ..self
        }
    }
}

#[cfg(test)]
mod tests;
