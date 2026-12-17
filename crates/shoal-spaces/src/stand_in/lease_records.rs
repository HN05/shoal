//! The records of leases, for the tests that lease nothing.
use std::collections::HashMap;

use anyhow::Result;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::HeldLeases;
use shoal_store::among::Among;
use shoal_store::{State, Write};

use crate::daemon::LeaseRecords;

/// Spaces that lease nothing: no simulator waits to be cleaned, and no
/// workspace reserved a port.
pub(crate) struct Unleased;

impl LeaseRecords for Unleased {
    fn leasing_workspaces(&self, state: &State, name: &str) -> Vec<SpaceId> {
        LeaseRecords::leasing_workspaces(&Absent, state, name)
    }

    fn interrupt_clean_requests(&self, _: &Write<'_>) -> Result<()> {
        Ok(())
    }

    fn held_leases(&self, _: &State, _: &Among) -> HashMap<SpaceId, HeldLeases> {
        HashMap::new()
    }

    fn release_ports_and_permits(&self, _: &Write<'_>, _: &SpaceId) {}

    fn workspace_ports(
        &self,
        _: &State,
        _: &SpaceId,
    ) -> Vec<shoal_protocol::model::PortReservation> {
        Vec::new()
    }
}
