//! The saved agents of spaces, as tests save them, with the sessions their
//! running agents report.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::Connection;
use shoal_core::execution::recovery::{Carried, SavedEntry};
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::among::Among;

use super::recorded::Recorded;
use crate::daemon::SavedRecords;

/// What spaces saved as the stand-in records it, whose running agents
/// report the sessions the stand-in records.
pub(crate) struct Unsaved(pub(crate) Recorded);

impl SavedRecords for Unsaved {
    fn of_space(&self, _: &Connection, id: &SpaceId) -> Result<Vec<SavedEntry>> {
        let saved = self.0.saved.lock().unwrap();
        Ok(saved.get(id).cloned().unwrap_or_default())
    }

    fn of_spaces(
        &self,
        _: &Connection,
        among: &Among,
    ) -> Result<HashMap<SpaceId, Vec<SavedEntry>>> {
        let saved = self.0.saved.lock().unwrap();
        Ok((saved.iter())
            .filter(|(id, _)| among.ids().contains(id))
            .map(|(id, entries)| (id.clone(), entries.clone()))
            .collect())
    }

    fn by_space(&self, _: &Connection) -> Result<HashMap<SpaceId, Vec<SavedEntry>>> {
        Ok(self.0.saved.lock().unwrap().clone())
    }

    fn continued(&self, _: &Connection, execution: &ExecutionId) -> Result<Carried> {
        let sessions = self.0.sessions.lock().unwrap();
        Ok(Carried {
            session: sessions.get(execution).map(|(_, session)| session.clone()),
            ..Carried::default()
        })
    }

    fn running_sessions(&self, _: &Connection, id: &SpaceId) -> Result<Vec<AgentSessionId>> {
        let sessions = self.0.sessions.lock().unwrap();
        Ok((sessions.values())
            .filter(|(space, _)| space == id)
            .map(|(_, session)| session.clone())
            .collect())
    }
}
