//! What a space releases when its worktree goes and the space stays, as
//! when a workspace becomes a chat.
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use crate::{ports, resources};

/// The ports and resource permits of `space` go with its worktree. Its
/// containers and simulators go before the worktree's removal, which
/// stops them.
pub fn release_with_worktree(tx: &Write<'_>, space: &SpaceId) {
    ports::records::forget_all(tx, space);
    resources::records::forget_leases(tx, space);
}

#[cfg(test)]
mod tests;
