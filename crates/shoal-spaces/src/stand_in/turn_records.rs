//! The records of agents' turns: what the agents a test runs report.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::AgentStatus;
use shoal_protocol::time::UnixTime;
use shoal_store::among::Among;

use crate::daemon::{AgentRecord, AgentTurn, TurnRecords};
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

    fn agent_turns(&self, _: &Connection, among: &Among) -> Result<HashMap<SpaceId, AgentTurn>> {
        let reported =
            (among.ids().iter()).filter_map(|id| Some((id.clone(), self.agents.state(id)?)));
        Ok(reported
            .map(|(id, turn)| {
                let turn = AgentTurn {
                    turn: Some(turn),
                    ..AgentTurn::default()
                };
                (id, turn)
            })
            .collect())
    }
}
