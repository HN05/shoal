//! The agent records of several spaces, read at once from the agents'
//! records.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::Connection;
use shoal_core::execution::recovery::{SavedFile, SavedKind};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::{AgentRecords, PendingStart};
use shoal_protocol::state::ExecutionState;
use shoal_store::among::Among;

use crate::daemon::{AgentTurn, Records};

/// What the agents' records hold of the agents of the spaces a read
/// covers.
pub(super) struct Agents {
    turns: HashMap<SpaceId, AgentTurn>,
    executions: HashMap<SpaceId, Vec<ExecutionState>>,
    queued: HashMap<SpaceId, PendingStart>,
    saved: HashMap<SpaceId, Vec<SavedFile>>,
}

impl Agents {
    pub(super) fn read(db: &Connection, records: &dyn Records, among: &Among) -> Result<Self> {
        Ok(Self {
            turns: records.turns().agent_turns(db, among)?,
            executions: records.executions().agent_states(db, among)?,
            queued: records.queue().pending_starts(db, among)?,
            saved: records.saved().of_spaces(db, among)?,
        })
    }

    /// The agent records of the space `id`.
    pub(super) fn of(&self, id: &SpaceId) -> AgentRecords {
        let turn = self.turns.get(id).cloned().unwrap_or_default();
        AgentRecords {
            executions: self.executions.get(id).cloned().unwrap_or_default(),
            turn: turn.turn,
            restarting: turn.restarting,
            untracked: turn.untracked,
            queued: self.queued.get(id).copied(),
            asleep: turn.asleep,
            recovery: self.recovers(id),
            last_session: self.saved(id, SavedKind::LastSession),
            // The store lists stopped agents before last sessions.
            stop_cause: (self.saved.get(id))
                .and_then(|files| files.first())
                .and_then(|file| file.cause.clone()),
        }
    }

    /// Whether the space `id` saved a stopped agent's record, which a
    /// restore starts from.
    pub(super) fn recovers(&self, id: &SpaceId) -> bool {
        self.saved(id, SavedKind::Stopped)
    }

    fn saved(&self, id: &SpaceId, kind: SavedKind) -> bool {
        (self.saved.get(id)).is_some_and(|files| files.iter().any(|file| file.kind == kind))
    }
}
