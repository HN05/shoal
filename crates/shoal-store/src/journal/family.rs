use anyhow::Result;
use rusqlite::{Connection, OptionalExtension};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;
use shoal_protocol::state::WorkspaceState;

use super::record_caused;

/// Record the creation of the space `id`, once its rows are in: the
/// creation, that it is ready when it starts so, and the new child of its
/// parent. A built-in space records nothing.
pub fn created(db: &Connection, id: &SpaceId) -> Result<()> {
    if id.is_built_in() {
        return Ok(());
    }
    record_caused(db, id, super::sources::created(db, id)?, None, None)?;
    if starts_ready(db, id)? {
        record_caused(db, id, SpaceEvent::Ready, None, None)?;
    }
    tell_parent(db, id, |child| SpaceEvent::ChildCreated { child })
}

/// Record that the space `id` leaves its parent, before its rows go.
pub fn leaving(db: &Connection, id: &SpaceId) -> Result<()> {
    tell_parent(db, id, |child| SpaceEvent::ChildRemoved { child })
}

/// Record for the parent of the space `id` the event `of` builds from the
/// space as a record names it. Space 0 and a parent another machine runs
/// keep no journal here.
fn tell_parent(
    db: &Connection,
    id: &SpaceId,
    of: impl FnOnce(shoal_protocol::model::SpaceRef) -> SpaceEvent,
) -> Result<()> {
    let Some(parent) = parent_id(db, id)?.filter(|parent| !parent.is_built_in()) else {
        return Ok(());
    };
    let Some(child) = crate::tree::space_ref_of(db, id)? else {
        return Ok(());
    };
    record_caused(db, &parent, of(child), None, None)
}

fn parent_id(db: &Connection, id: &SpaceId) -> Result<Option<SpaceId>> {
    Ok(db
        .query_row(
            "SELECT parent_id FROM space_parents WHERE space_id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?)
}

/// Whether the space `id` is a workspace that is ready as it is created.
fn starts_ready(db: &Connection, id: &SpaceId) -> Result<bool> {
    crate::exists(
        db,
        "SELECT 1 FROM workspaces WHERE id=?1 AND state=?2",
        rusqlite::params![id, WorkspaceState::Ready],
    )
}

#[cfg(test)]
mod tests;
