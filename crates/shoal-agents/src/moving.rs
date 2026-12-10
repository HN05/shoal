//! The spaces a recorded move takes, whose agents stay stopped here until
//! the move ends, so they never run on two machines.
use std::collections::HashSet;

use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;

use crate::refusal::{Reason, Refusal};

/// Refuse an agent in the space `id` while it is among the `moving` spaces.
pub(crate) fn ensure_not_moving(
    db: &Connection,
    moving: &HashSet<SpaceId>,
    id: &SpaceId,
) -> Result<()> {
    if moving.contains(id) {
        let space = shoal_store::spaces::shown(db, id)?;
        let message =
            format!("a move of space {space} is in progress; its agents start where the move ends");
        return Err(Refusal::new(Reason::MoveInProgress, message).into());
    }
    Ok(())
}

/// Refuse a wait for the space `id` while it is among the `moving` spaces:
/// the move would end it here and so clear the wait.
pub(crate) fn ensure_waitable(
    db: &Connection,
    moving: &HashSet<SpaceId>,
    id: &SpaceId,
) -> Result<()> {
    if moving.contains(id) {
        let space = shoal_store::spaces::shown(db, id)?;
        let message = format!(
            "a move of space {space} is in progress; wait for it once the move ends, from the machine it moved to"
        );
        return Err(Refusal::new(Reason::MoveInProgress, message).into());
    }
    Ok(())
}
