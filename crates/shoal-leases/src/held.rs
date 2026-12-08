//! The leases a space holds that keep it from cleanup.
use std::collections::HashMap;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::HeldLeases;
use shoal_store::State;
use shoal_store::among::Among;

use crate::{containers, resources, sim};

/// The leases each space `among` covers holds that keep it, of those that
/// hold any. A simulator keeps the space while it leases it, and containers
/// while they may run.
pub fn held_among(state: &State, among: &Among) -> HashMap<SpaceId, HeldLeases> {
    let covered = |space: &SpaceId| among.ids().contains(space);
    let mut held: HashMap<SpaceId, HeldLeases> = HashMap::new();
    for lease in resources::leases(state, None) {
        if covered(&lease.workspace_id) {
            held.entry(lease.workspace_id).or_default().permits = true;
        }
    }
    for space in sim::records::holders(state).filter(|space| covered(space)) {
        held.entry(space.clone()).or_default().simulators = true;
    }
    let projects = containers::records::states(state).filter(|(space, _)| covered(space));
    for (space, project) in projects {
        held.entry(space.clone()).or_default().containers |= project.active();
    }
    held
}

#[cfg(test)]
mod tests;
