//! The records of the agent queue, for the tests that queue no agent.
use shoal_store::State;
use std::collections::{HashMap, HashSet};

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
    fn queued_agent(&self, _: &State, _: &SpaceId) -> Option<Agent> {
        Default::default()
    }

    fn launch_waits(&self, _: &State, _: &SpaceId) -> shoal_daemon_base::blockers::LaunchWaits {
        Default::default()
    }

    fn retain_waits(
        &self,
        tx: &shoal_store::Write<'_>,
        id: &SpaceId,
        waits: shoal_daemon_base::blockers::LaunchWaits,
    ) -> anyhow::Result<()> {
        QueueRecords::retain_waits(&Absent, tx, id, waits)
    }

    fn launch_waits_to_open(&self, state: &State, id: &SpaceId) -> bool {
        QueueRecords::launch_waits_to_open(&Absent, state, id)
    }

    fn pending_starts(&self, _: &State, _: &Among) -> HashMap<SpaceId, PendingStart> {
        HashMap::new()
    }

    fn queued_launches(&self, _: &State, _: &Among) -> HashSet<SpaceId> {
        HashSet::new()
    }

    fn space_waits(&self, _: &State) -> Vec<SpaceWait> {
        Vec::new()
    }

    fn launch_space(&self, _: &State, _: &str) -> Option<SpaceId> {
        None
    }
}

/// Spaces whose newest queue entry launches an agent, as one a user queued.
pub(crate) struct Launching;

impl QueueRecords for Launching {
    fn queued_agent(&self, _: &State, _: &SpaceId) -> Option<Agent> {
        Some("claude".parse().expect("a valid agent"))
    }

    fn launch_waits(&self, _: &State, _: &SpaceId) -> shoal_daemon_base::blockers::LaunchWaits {
        Default::default()
    }

    fn retain_waits(
        &self,
        tx: &shoal_store::Write<'_>,
        id: &SpaceId,
        waits: shoal_daemon_base::blockers::LaunchWaits,
    ) -> anyhow::Result<()> {
        QueueRecords::retain_waits(&Absent, tx, id, waits)
    }

    fn launch_waits_to_open(&self, state: &State, id: &SpaceId) -> bool {
        QueueRecords::launch_waits_to_open(&Absent, state, id)
    }

    fn pending_starts(&self, _: &State, _: &Among) -> HashMap<SpaceId, PendingStart> {
        HashMap::new()
    }

    fn queued_launches(&self, _: &State, _: &Among) -> HashSet<SpaceId> {
        HashSet::new()
    }

    fn space_waits(&self, _: &State) -> Vec<SpaceWait> {
        Vec::new()
    }

    fn launch_space(&self, _: &State, _: &str) -> Option<SpaceId> {
        None
    }
}
