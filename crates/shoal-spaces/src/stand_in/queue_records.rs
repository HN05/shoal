//! The records of the agent queue, for the tests that queue no agent.
use shoal_store::Read;
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent::Agent;
use shoal_protocol::space_state::PendingStart;
use shoal_store::among::Among;

use crate::daemon::QueueRecords;
use crate::moves::SpaceWait;

/// Spaces with no entry in the agent queue.
pub(crate) struct Unqueued;

impl QueueRecords for Unqueued {
    fn queued_agent(&self, _: &Read<'_>, _: &SpaceId) -> Result<Option<Agent>> {
        Ok(Default::default())
    }

    fn launch_waits_to_open(&self, db: &Read<'_>, id: &SpaceId) -> Result<bool> {
        QueueRecords::launch_waits_to_open(&Absent, db, id)
    }

    fn pending_starts(&self, _: &Read<'_>, _: &Among) -> Result<HashMap<SpaceId, PendingStart>> {
        Ok(HashMap::new())
    }

    fn queued_launches(&self, _: &Read<'_>, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    fn space_waits(&self, _: &Read<'_>) -> Result<Vec<SpaceWait>> {
        Ok(Vec::new())
    }
}

/// Spaces whose newest queue entry launches an agent, as one a user queued.
pub(crate) struct Launching;

impl QueueRecords for Launching {
    fn queued_agent(&self, _: &Read<'_>, _: &SpaceId) -> Result<Option<Agent>> {
        Ok(Some("claude".parse()?))
    }

    fn launch_waits_to_open(&self, db: &Read<'_>, id: &SpaceId) -> Result<bool> {
        QueueRecords::launch_waits_to_open(&Absent, db, id)
    }

    fn pending_starts(&self, _: &Read<'_>, _: &Among) -> Result<HashMap<SpaceId, PendingStart>> {
        Ok(HashMap::new())
    }

    fn queued_launches(&self, _: &Read<'_>, _: &Among) -> Result<HashSet<SpaceId>> {
        Ok(HashSet::new())
    }

    fn space_waits(&self, _: &Read<'_>) -> Result<Vec<SpaceWait>> {
        Ok(Vec::new())
    }
}
