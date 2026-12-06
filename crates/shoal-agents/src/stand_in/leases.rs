//! The running leases a test gives asleep agents, which memory pressure
//! stops.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::model::PortReservation;
use std::sync::atomic::Ordering;

use super::Recorded;
use crate::daemon::Leases;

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

    fn reserved_ports<'a>(
        &'a self,
        id: &'a SpaceId,
    ) -> BoxFuture<'a, Result<Vec<PortReservation>>> {
        Absent.reserved_ports(id)
    }
}
