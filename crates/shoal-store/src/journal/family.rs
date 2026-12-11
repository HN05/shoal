use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;
use shoal_protocol::state::WorkspaceState;

use super::record_caused;
use crate::Read;
use crate::parent_records::{named_parent, parent_id};

/// Record the creation of the space `id`, once its rows and its link are
/// in: the creation, that it is ready when it starts so, and the new child
/// of its parent. A built-in space records nothing.
pub fn created(db: &Read<'_>, id: &SpaceId) -> Result<()> {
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
pub fn leaving(db: &Read<'_>, id: &SpaceId) -> Result<()> {
    tell_parent(db, id, |child| SpaceEvent::ChildRemoved { child })
}

/// Record that the space `id` moved below another parent, once its link,
/// which named `before`, names another: that parent, or none once it is
/// top-level.
pub fn relinked(db: &Read<'_>, id: &SpaceId, before: Option<&SpaceId>) -> Result<()> {
    if parent_id(db.state(), id).as_ref() == before {
        return Ok(());
    }
    let parent = named_parent(db, db.state(), id)?;
    record_caused(db, id, SpaceEvent::ParentChanged { parent }, None, None)
}

/// Record for the parent of the space `id` the event `of` builds from the
/// space as a record names it. A top-level space, and one whose parent
/// another machine runs, tell no journal here.
fn tell_parent(
    db: &Read<'_>,
    id: &SpaceId,
    of: impl FnOnce(shoal_protocol::model::SpaceRef) -> SpaceEvent,
) -> Result<()> {
    let Some(parent) = parent_id(db.state(), id) else {
        return Ok(());
    };
    let Some(child) = crate::tree::space_ref_of(db, id)? else {
        return Ok(());
    };
    record_caused(db, &parent, of(child), None, None)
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
