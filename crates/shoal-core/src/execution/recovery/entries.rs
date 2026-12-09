use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent_ends::EndCause;
use shoal_states::states;

use super::{LastSession, Record, Restorer};
use crate::{agent::Agent, time::UnixTime};

states!(
    SavedStage {
        /// The daemon saved the agent before a stop reached it.
        Stopping => "stopping",
        /// The agent stopped with its work unfinished.
        Stopped => "stopped",
        /// The agent stopped or exited, and a restore continues its
        /// session.
        LastSession => "last_session",
        /// A pause stopped a command, which `shoal resume` reports.
        Command => "command",
    }
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedKind {
    Stopped,
    LastSession,
    Command,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedEntry {
    pub execution: ExecutionId,
    pub saved_at: UnixTime,
    pub restorer: Restorer,
    pub claimed: bool,
    pub value: SavedValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedValue {
    Stopped(Box<Record>),
    LastSession(Box<LastSession>),
    Command(Vec<String>),
}

impl SavedEntry {
    pub fn kind(&self) -> SavedKind {
        match self.value {
            SavedValue::Stopped(_) => SavedKind::Stopped,
            SavedValue::LastSession(_) => SavedKind::LastSession,
            SavedValue::Command(_) => SavedKind::Command,
        }
    }

    pub fn cause(&self) -> Option<EndCause> {
        match &self.value {
            SavedValue::Stopped(record) => Some(record.cause.clone().unwrap_or(EndCause::Unknown)),
            SavedValue::LastSession(last) => last.stop.as_ref().and_then(|stop| stop.cause.clone()),
            SavedValue::Command(_) => None,
        }
    }

    pub fn agent(&self) -> Option<&Agent> {
        match &self.value {
            SavedValue::Stopped(record) => Some(&record.agent),
            SavedValue::LastSession(last) => Some(&last.agent),
            SavedValue::Command(_) => None,
        }
    }
}
