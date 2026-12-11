use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::{EventKind, SpaceEvent};
use shoal_protocol::state::WorkspaceState;

use super::record_caused;
use crate::Write;
use crate::log::{self, EntryClass};
use crate::parent_records::{named_parent, parent_id};

/// Record the creation of the space `id`, once its rows and its link are
/// in: the creation, that it is ready when it starts so, and the new child
/// of its parent. A built-in space records nothing, and nor does one whose
/// creation the journal holds since its last removal, such as a pooled CI
/// job's task space that a machine records again on each claim.
pub fn created(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    if id.is_built_in() || holds_creation(db, id)? {
        return Ok(());
    }
    record_caused(db, id, super::sources::created(&db.read(), id)?, None, None)?;
    if starts_ready(db, id)? {
        record_caused(db, id, SpaceEvent::Ready, None, None)?;
    }
    tell_parent(db, id, |child| SpaceEvent::ChildCreated { child })
}

/// Record that the space `id` leaves its parent, before its rows go.
pub fn leaving(db: &Write<'_>, id: &SpaceId) -> Result<()> {
    tell_parent(db, id, |child| SpaceEvent::ChildRemoved { child })
}

/// Record that the space `id` moved below another parent, once its link,
/// which named `before`, names another: that parent, or none once it is
/// top-level.
pub fn relinked(db: &Write<'_>, id: &SpaceId, before: Option<&SpaceId>) -> Result<()> {
    let state = db.state();
    if parent_id(&state, id).as_ref() == before {
        return Ok(());
    }
    let parent = named_parent(db, &state, id)?;
    record_caused(db, id, SpaceEvent::ParentChanged { parent }, None, None)
}

/// Record for the parent of the space `id` the event `of` builds from the
/// space as a record names it. A top-level space, one below a built-in
/// space, which keeps no log, and one whose parent another machine runs
/// tell no journal here.
fn tell_parent(
    db: &Write<'_>,
    id: &SpaceId,
    of: impl FnOnce(shoal_protocol::model::SpaceRef) -> SpaceEvent,
) -> Result<()> {
    let parent = parent_id(&db.state(), id).filter(|parent| !parent.is_built_in());
    let Some(parent) = parent else {
        return Ok(());
    };
    let Some(child) = crate::tree::space_ref_of(db, id)? else {
        return Ok(());
    };
    record_caused(db, &parent, of(child), None, None)
}

/// Whether the journal holds the creation of the space `id` since its last
/// removal.
fn holds_creation(db: &Connection, id: &SpaceId) -> Result<bool> {
    let lifecycle = [EventKind::Created, EventKind::Removed];
    let newest = log::Query {
        space: Some(id.clone()),
        class: Some(EntryClass::Journal),
        kinds: Some(lifecycle.map(|kind| kind.as_str().to_owned()).to_vec()),
        ..log::Query::newest(1)
    };
    let newest = log::headers(db, &newest)?
        .pop()
        .and_then(|entry| entry.kind);
    Ok(newest.as_deref() == Some(EventKind::Created.as_str()))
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
