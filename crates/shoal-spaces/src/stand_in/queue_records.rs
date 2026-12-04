//! The records of the agent queue, for the tests that queue no agent.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent::Agent;
use shoal_protocol::space_state::PendingStart;
use shoal_store::among::Among;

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

    fn pending_starts(&self, _: &Connection, _: &Among) -> Result<HashMap<SpaceId, PendingStart>> {
        Ok(HashMap::new())
    }

    fn queued_launches(&self, _: &Connection, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }
}

/// Spaces whose newest queue entry launches an agent, as one a user queued.
pub(crate) struct Launching;

impl QueueRecords for Launching {
    fn queued_agent(&self, _: &Connection, _: &SpaceId) -> Result<Option<Agent>> {
        Ok(Some("claude".parse()?))
    }

    fn launch_waits_to_open(&self, db: &Connection, id: &SpaceId) -> Result<bool> {
        QueueRecords::launch_waits_to_open(&Absent, db, id)
    }

    fn pending_starts(&self, _: &Connection, _: &Among) -> Result<HashMap<SpaceId, PendingStart>> {
        Ok(HashMap::new())
    }

    fn queued_launches(&self, _: &Connection, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }
}
