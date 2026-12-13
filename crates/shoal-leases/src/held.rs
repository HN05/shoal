use std::collections::HashMap;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_state::HeldLeases;
use shoal_store::State;
use shoal_store::among::Among;

use crate::{containers, resources, sim};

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
