//! The leases a space holds that keep it from cleanup.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::HeldLeases;

/// A simulator keeps the space while it leases it, and containers while
/// they may run.
pub fn held(db: &Connection, id: &SpaceId) -> Result<HeldLeases> {
    let simulators = crate::sim::records::list(db, Some(id))?;
    let containers = crate::containers::records::find(db, id)?;
    Ok(HeldLeases {
        permits: !crate::resources::leases(db, Some(id))?.is_empty(),
        simulators: simulators.iter().any(|sim| sim.workspace_id.is_some()),
        containers: containers.is_some_and(|recorded| recorded.project.state.active()),
    })
}
