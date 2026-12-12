//! The spaces a recorded move takes, whose agents stay stopped here until
//! the move ends, so they never run on two machines.
use shoal_store::Read;
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use crate::refusal::{Reason, Refusal};

/// Refuse an agent in the space `id` while it is among the `moving` spaces.
pub(crate) fn ensure_not_moving(
    db: &Read<'_>,
    moving: &HashSet<SpaceId>,
    id: &SpaceId,
) -> Result<()> {
    if moving.contains(id) {
        let space = shoal_store::spaces::shown(db.state(), id);
        let message = format!(
            "space {space} is moving. Start agents on the destination machine after the move finishes"
        );
        return Err(Refusal::new(Reason::MoveInProgress, message).into());
    }
    Ok(())
}

/// Refuse a wait for the space `id` while it is among the `moving` spaces:
/// the move would end it here and so clear the wait.
pub(crate) fn ensure_waitable(
    db: &Read<'_>,
    moving: &HashSet<SpaceId>,
    id: &SpaceId,
) -> Result<()> {
    if moving.contains(id) {
        let space = shoal_store::spaces::shown(db.state(), id);
        let message = format!(
            "space {space} is moving. Retry the wait on the destination machine after the move finishes"
        );
        return Err(Refusal::new(Reason::MoveInProgress, message).into());
    }
    Ok(())
}
