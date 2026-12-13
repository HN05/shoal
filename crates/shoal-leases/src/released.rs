use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::{ports, resources};

/// Containers and simulators go before the worktree's removal, which stops
/// them.
pub fn release_with_worktree(tx: &Write<'_>, space: &SpaceId) {
    ports::records::forget_all(tx, space);
    resources::records::forget_leases(tx, space);
}

#[cfg(test)]
mod tests;
