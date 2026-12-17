use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::{ports, resources};

/// Containers and simulators go before, with what runs in the space, which
/// stops them.
pub fn release_ports_and_permits(tx: &Write<'_>, space: &SpaceId) {
    ports::records::forget_all(tx, space);
    resources::records::forget_leases(tx, space);
}

#[cfg(test)]
mod tests;
