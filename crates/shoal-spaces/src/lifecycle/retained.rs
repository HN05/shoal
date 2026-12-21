use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;
use shoal_store::lifecycle::Reservation;
use shoal_store::transitions::Transition;

use crate::events::{self, SpaceEvent};
use crate::model::EventCause;
use crate::state::WorkspaceState::{self, Failed, Removing};
use crate::store::Store;
use crate::workspace::lifecycle::{finish, move_space_to};

pub(super) fn retain(db: &Write<'_>, id: &SpaceId, cause: EventCause, error: &str) -> Result<()> {
    match move_space_to(db, id, &[Removing], Failed, Some(error))? {
        Transition::Moved => events::record(db, id, SpaceEvent::Retained, cause, Some(error)),
        Transition::Stale(_) | Transition::Gone => Ok(()),
    }
}

pub(super) async fn retain_workspace(
    store: &Store,
    id: &SpaceId,
    reservation: Reservation,
    state: WorkspaceState,
    cause: EventCause,
    error: &anyhow::Error,
) -> Result<()> {
    let (id, error) = (id.clone(), format!("{error:#}"));
    let retained = store.write(move |tx| {
        finish(tx, &reservation, state, Some(&error))?;
        events::record(tx, &id, SpaceEvent::Retained, cause, Some(&error))?;
        Ok(reservation)
    });
    retained.await?.end();
    Ok(())
}

#[cfg(test)]
mod tests;
