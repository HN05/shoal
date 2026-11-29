//! The records of the agent queue, for the tests that queue no agent.
use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent::Agent;

use crate::daemon::QueueRecords;

/// Spaces with no entry in the agent queue.
pub(crate) struct Unqueued;

impl QueueRecords for Unqueued {
    fn queued_agent(&self, _: &Connection, _: &SpaceId) -> Result<Option<Agent>> {
        Ok(Default::default())
    }

    fn launch_waits_to_open(&self, db: &Connection, id: &SpaceId) -> Result<bool> {
        QueueRecords::launch_waits_to_open(&Absent, db, id)
    }
}
