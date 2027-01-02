use std::collections::HashMap;

use shoal_core::execution::recovery::{Carried, SavedEntry};
use shoal_daemon_base::foreign_follow_ups::ForeignFollowUps;
use shoal_ids::agent_session_ids::AgentSessionId;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::transcripts::ReportedSession;
use shoal_store::among::Among;
use shoal_store::{State, Write};

use super::recorded::Recorded;
use crate::daemon::SavedRecords;

pub(crate) struct Unsaved(pub(crate) Recorded);

impl SavedRecords for Unsaved {
    fn of_space(&self, _: &State, id: &SpaceId) -> Vec<SavedEntry> {
        let saved = self.0.saved.lock().unwrap();
        saved.get(id).cloned().unwrap_or_default()
    }

    fn of_spaces(&self, _: &State, among: &Among) -> HashMap<SpaceId, Vec<SavedEntry>> {
        let saved = self.0.saved.lock().unwrap();
        (saved.iter())
            .filter(|(id, _)| among.ids().contains(id))
            .map(|(id, entries)| (id.clone(), entries.clone()))
            .collect()
    }

    fn by_space(&self, _: &State) -> HashMap<SpaceId, Vec<SavedEntry>> {
        self.0.saved.lock().unwrap().clone()
    }

    fn continued(&self, _: &State, execution: &ExecutionId) -> Carried {
        let sessions = self.0.sessions.lock().unwrap();
        Carried {
            session: sessions.get(execution).map(|(_, session)| session.clone()),
            ..Carried::default()
        }
    }

    fn running_sessions(&self, _: &State, id: &SpaceId) -> Vec<AgentSessionId> {
        let sessions = self.0.sessions.lock().unwrap();
        (sessions.values())
            .filter(|(space, _)| space == id)
            .map(|(_, session)| session.clone())
            .collect()
    }

    fn cleared_sessions(&self, _: &State, _: &SpaceId) -> Vec<ReportedSession> {
        Vec::new()
    }

    fn finish_agents(&self, _: &Write<'_>, id: &SpaceId) -> anyhow::Result<ForeignFollowUps> {
        Ok(ForeignFollowUps::new(FinishedAgents(id.clone())))
    }
}

/// The agents' follow-ups of [`SavedRecords::finish_agents`], which the
/// stand-in records nothing else for.
#[derive(Debug, PartialEq)]
pub(crate) struct FinishedAgents(pub(crate) SpaceId);
