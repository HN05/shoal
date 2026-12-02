//! The records of agents' turns: what the agents a test runs report.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::AgentStatus;
use shoal_protocol::time::UnixTime;

use crate::daemon::{AgentRecord, TurnRecords};
use crate::stand_in::Recorded;

/// The state each agent a test runs reports; none sleeps, waits for a wake
/// or restarts.
impl TurnRecords for Recorded {
    fn agent_record(&self, _: &Connection, id: &SpaceId) -> Result<AgentRecord> {
        let status = |state| AgentStatus {
            state,
            since: UnixTime::EPOCH,
            prompt_cache_expires_at: None,
        };
        Ok(AgentRecord {
            state: self.agents.state(id).map(status),
            sleep: None,
            wake_at: None,
            asleep: None,
            restart: None,
            restarting: false,
            untracked: false,
        })
    }
}
