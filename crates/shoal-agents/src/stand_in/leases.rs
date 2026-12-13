//! The leases a test gives agents: running ones of asleep agents, which
//! memory pressure stops, and no ports.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::model::PortReservation;
use shoal_store::State;
use std::sync::atomic::Ordering;

use super::Recorded;
use crate::daemon::{LeaseRecords, Leases};

impl Leases for Recorded {
    fn stop_a_sleepers_running_lease(&self) -> BoxFuture<'_, bool> {
        let taken = (self.asleep_leases).try_update(Ordering::SeqCst, Ordering::SeqCst, |held| {
            held.checked_sub(1)
        });
        Box::pin(async move { taken.is_ok() })
    }

    fn release_execution_leases<'a>(&'a self, _: &'a ExecutionId) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    fn release_ended_leases_of<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<()>> {
        self.observe_completion("release");
        if self.fail_release.load(Ordering::Relaxed) {
            return Box::pin(async { anyhow::bail!("lease failure") });
        }
        Box::pin(async { Ok(()) })
    }

    fn give_demo_its_leases<'a>(
        &'a self,
        execution: &'a ExecutionId,
        id: &'a SpaceId,
        launch: &'a shoal_protocol::demos::Launch,
    ) -> BoxFuture<'a, Result<()>> {
        Absent.give_demo_its_leases(execution, id, launch)
    }
}

impl LeaseRecords for Recorded {
    /// The fixture's workspaces reserve no ports.
    fn workspace_ports(&self, _: &State, _: &SpaceId) -> Vec<PortReservation> {
        Vec::new()
    }
}
