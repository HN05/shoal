use shoal_store::State;
use std::collections::HashSet;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use crate::refusal::{Reason, Refusal};

/// An agent that started here could run on two machines.
pub(crate) fn ensure_not_moving(
    state: &State,
    moving: &HashSet<SpaceId>,
    id: &SpaceId,
) -> Result<()> {
    if moving.contains(id) {
        let space = shoal_store::spaces::shown(state, id);
        let message = format!(
            "space {space} is moving. Start agents on the destination machine after the move finishes"
        );
        return Err(Refusal::new(Reason::MoveInProgress, message).into());
    }
    Ok(())
}

/// The move would end the wait here and so clear it.
pub(crate) fn ensure_waitable(
    state: &State,
    moving: &HashSet<SpaceId>,
    id: &SpaceId,
) -> Result<()> {
    if moving.contains(id) {
        let space = shoal_store::spaces::shown(state, id);
        let message = format!(
            "space {space} is moving. Retry the wait on the destination machine after the move finishes"
        );
        return Err(Refusal::new(Reason::MoveInProgress, message).into());
    }
    Ok(())
}
