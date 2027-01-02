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
    pub model: ModelChoice,
    pub mode: shoal_protocol::config::modes::ModeName,
    pub narrowing: shoal_protocol::config::permissions::PermissionsConfig,
    pub command: Vec<OsString>,
    pub automatic: bool,
    pub handoff_delivered: bool,
    pub proxy: Option<crate::proxy::Proxy>,
}

impl Recovery {
    pub fn tracked(&self) -> TrackedAgent {
        TrackedAgent {
            name: self.agent.clone(),
            model: self.model.clone(),
            mode: self.mode.clone(),
            narrowing: self.narrowing,
            new_session: None,
        }
    }
}

pub trait RecordExt: Sized {
    fn new(
        agent: &TrackedAgent,
        cause: Option<&EndCause>,
        stage: Stage,
        origin: Option<Origin>,
    ) -> Self;

    fn into_last_session(self, id: ExecutionId, at: Option<UnixTime>) -> LastSession;

    fn between_turns(&self) -> bool;

    fn moved(self) -> Self;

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
            restart: None,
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
            restart: self.restart,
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
