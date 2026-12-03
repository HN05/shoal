//! The saved agents of spaces, for the tests whose spaces saved none, with
//! the sessions their running agents report.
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

/// Spaces that saved no agent, whose running agents report the sessions
/// the stand-in records.
pub(crate) struct Unsaved(pub(crate) Recorded);

impl SavedRecords for Unsaved {
    fn of_space(&self, _: &Connection, _: &SpaceId) -> Result<Vec<SavedEntry>> {
        Ok(Vec::new())
    }

    fn of_spaces(&self, _: &Connection, _: &Among) -> Result<HashMap<SpaceId, Vec<SavedEntry>>> {
        Ok(HashMap::new())
    }

    fn by_space(&self, _: &Connection) -> Result<HashMap<SpaceId, Vec<SavedEntry>>> {
        Ok(HashMap::new())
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
