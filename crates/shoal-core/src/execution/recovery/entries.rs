//! What a space saved for `shoal resume`, as the store keeps it: a stopped
//! agent, a last session or a stopped command for each execution.
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::agent_ends::EndCause;
use shoal_states::states;

use super::{LastSession, Record, Restorer};
use crate::{agent::Agent, time::UnixTime};

states!(
    /// Where what an execution saved stands, which its row records.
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

/// The kind of what an execution saved, whatever its stop's stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedKind {
    Stopped,
    LastSession,
    Command,
}

/// What one execution of a space saved, as the store keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedEntry {
    pub execution: ExecutionId,
    /// When it was saved, which is when its agent or command stopped.
    pub saved_at: UnixTime,
    /// What brings it back besides `shoal resume`.
    pub restorer: Restorer,
    /// A restore holds it.
    pub claimed: bool,
    pub value: SavedValue,
}

/// What an execution saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SavedValue {
    /// A stopped agent, with its stop's stage and the wrapper that waits to
    /// restore it in its record.
    Stopped(Box<Record>),
    LastSession(Box<LastSession>),
    /// A stopped command's arguments.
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

    /// Why its agent stopped: [`EndCause::Unknown`] for a stopped agent
    /// whose record names none, and none for a last session of an agent
    /// that exited on its own, or for a command.
    pub fn cause(&self) -> Option<EndCause> {
        match &self.value {
            SavedValue::Stopped(record) => Some(record.cause.clone().unwrap_or(EndCause::Unknown)),
            SavedValue::LastSession(last) => last.stop.as_ref().and_then(|stop| stop.cause.clone()),
            SavedValue::Command(_) => None,
        }
    }

    /// The agent it saved; none for a command.
    pub fn agent(&self) -> Option<&Agent> {
        match &self.value {
            SavedValue::Stopped(record) => Some(&record.agent),
            SavedValue::LastSession(last) => Some(&last.agent),
            SavedValue::Command(_) => None,
        }
    }
}
