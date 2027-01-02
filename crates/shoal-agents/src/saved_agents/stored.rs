use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent::{Agent, ModelChoice};
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::config::{modes::ModeName, permissions::PermissionsConfig};
use shoal_protocol::executions::{Copied, HandoffBrief, LastSession, Record, Stage, Stop};
use shoal_protocol::model::RestartBrief;
use shoal_protocol::processes::Identity;
use shoal_protocol::sessions::Origin;
use shoal_protocol::state::AgentState;
use shoal_protocol::time::UnixTime;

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
    pub fn saved_at(&self) -> UnixTime {
        match self {
            Self::Agent(agent) => agent.saved_at,
            Self::Command { saved_at, .. } => *saved_at,
        }
    }
}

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
    pub restart: Option<RestartBrief>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<AgentState>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_load: bool,
    /// Set while its restorer is that wrapper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<Identity>,
    /// Set while its restorer is the agent queue.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub environment: BTreeMap<String, String>,
}

impl AgentDetails {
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
            restart: record.restart,
            turn: record.turn,
            for_load: record.for_load,
            waiting: record.waiting,
            environment: BTreeMap::new(),
        }
    }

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
            restart: last.restart,
            turn: last.turn,
            for_load: false,
            waiting: None,
            environment: BTreeMap::new(),
        }
    }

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
            restart: self.restart.clone(),
            turn: self.turn,
            model: self.model.clone(),
            mode: self.mode.clone(),
            narrowing: self.narrowing,
            for_load: self.for_load,
        }
    }

    pub fn last_session(&self, execution: ExecutionId) -> LastSession {
        LastSession {
            execution,
            agent: self.agent.clone(),
            session: self.session.clone(),
            moved: self.moved,
            copied: self.copied,
            converted: self.converted,
            handoff: self.handoff.clone(),
            restart: self.restart.clone(),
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

    /// A prompt the agent was never told stays unless `brief` names another.
    pub fn restarted_with(self, brief: RestartBrief) -> Self {
        let untold = self.restart.clone().unwrap_or_default();
        let brief = RestartBrief {
            fresh: brief.fresh || untold.fresh,
            prompt: brief.prompt.or(untold.prompt),
        };
        let briefed = Self {
            restart: Some(brief.clone()),
            ..self
        };
        match brief.fresh {
            true => Self {
                session: None,
                moved: false,
                copied: None,
                converted: false,
                handoff: None,
                ..briefed
            },
            false => briefed,
        }
    }

    /// A later save without a field, such as shutdown racing an overload stop,
    /// keeps the value saved first.
    pub fn over(self, earlier: &Self) -> Self {
        let saved = Self {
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
        };
        match &earlier.restart {
            Some(brief) => saved.restarted_with(brief.clone()),
            None => saved,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
