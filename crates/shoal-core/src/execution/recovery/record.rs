//! A stopped agent's record, and the restore of an agent as its launch
//! resolves it.
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent_ends::EndCause;
use shoal_protocol::executions::TrackedAgent;
use std::ffi::OsString;

use super::{LastSession, Record, Stage, Stop, StopExt as _, ending::idle};
use crate::{
    agent::{Agent, ModelChoice},
    time::UnixTime,
};
use shoal_protocol::sessions::Origin;

#[derive(Debug)]
pub struct Recovery {
    pub agent: Agent,
    /// The model and effort the agent runs with, which its restore keeps.
    pub model: ModelChoice,
    /// The mode the agent started in, which its restore keeps.
    pub mode: shoal_protocol::config::modes::ModeName,
    /// The `--permission` narrowing it started with, which its restore keeps.
    pub narrowing: shoal_protocol::config::permissions::PermissionsConfig,
    pub command: Vec<OsString>,
    pub automatic: bool,
    /// Whether `command` carries the handoff message as the agent's prompt.
    pub handoff_delivered: bool,
    /// The proxy `command` was resolved to go through, from the same
    /// settings.
    pub proxy: Option<crate::proxy::Proxy>,
}

impl Recovery {
    /// The agent it restores, with the model and effort it runs with.
    pub fn tracked(&self) -> TrackedAgent {
        TrackedAgent {
            name: self.agent.clone(),
            model: self.model.clone(),
            mode: self.mode.clone(),
            narrowing: self.narrowing,
            new_session: false,
        }
    }
}

/// Operations on the client type [`Record`] that only the `shoal` command uses.
pub trait RecordExt: Sized {
    /// The record of `agent`, stopped for `cause`.
    fn new(
        agent: &TrackedAgent,
        cause: Option<&EndCause>,
        stage: Stage,
        origin: Option<Origin>,
    ) -> Self;

    /// This record, saved `at`, as the last session of execution `id`,
    /// which keeps its agent, session, place and stop.
    fn into_last_session(self, id: ExecutionId, at: Option<UnixTime>) -> LastSession;

    /// Whether the agent stopped between turns, with no work in flight. One
    /// whose turn is unknown counts as interrupted mid-turn.
    fn between_turns(&self) -> bool;

    /// This record where neither its session nor its place exists, such as
    /// on another machine, and no wrapper waits to restore it.
    fn moved(self) -> Self;

    /// This record on another machine, where its place does not exist and no
    /// wrapper waits to restore it, but its session may.
    fn elsewhere(self) -> Self;
}

impl RecordExt for Record {
    fn new(
        agent: &TrackedAgent,
        cause: Option<&EndCause>,
        stage: Stage,
        origin: Option<Origin>,
    ) -> Self {
        Self {
            agent: agent.name.normalized(),
            cause: cause.cloned(),
            stage: Some(stage),
            origin,
            waiting: None,
            session: None,
            moved: false,
            copied: None,
            converted: false,
            handoff: None,
            turn: None,
            model: agent.model.clone(),
            mode: agent.mode.clone(),
            narrowing: agent.narrowing,
            for_load: false,
        }
    }

    fn into_last_session(self, id: ExecutionId, at: Option<UnixTime>) -> LastSession {
        let stop = Stop::of(&self, at);
        LastSession {
            execution: id,
            agent: self.agent,
            session: self.session,
            moved: self.moved,
            copied: self.copied,
            converted: self.converted,
            handoff: self.handoff,
            origin: self.origin,
            stop: Some(stop),
            turn: self.turn,
            model: self.model,
            mode: self.mode,
            narrowing: self.narrowing,
        }
    }

    fn between_turns(&self) -> bool {
        idle(self.turn)
    }

    fn moved(self) -> Self {
        Self {
            session: None,
            moved: true,
            ..self.elsewhere()
        }
    }

    fn elsewhere(self) -> Self {
        Self {
            origin: None,
            waiting: None,
            ..self
        }
    }
}
