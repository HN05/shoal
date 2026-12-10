//! The rows of reviews the user or a space writes, each operation in the
//! caller's connection or transaction.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_store::Write;

use super::Writer;
use crate::reviews::{ReviewId, ReviewState, ReviewTarget};
use crate::store::{Opener, OpenerKind};

/// The columns that name a writer: who writes, and the space that does,
/// space 0 for the user.
fn columns(writer: &Writer) -> (OpenerKind, SpaceId) {
    match writer {
        Writer::User => (OpenerKind::User, SpaceId::root()),
        Writer::Space(id) => (OpenerKind::Space, id.clone()),
    }
}

/// Start `writer`'s pending review of the workspace `workspace`, or find the
/// one it has.
pub fn start(
    db: &Write<'_>,
    workspace: &SpaceId,
    writer: &Writer,
    now: UnixTime,
) -> Result<ReviewId> {
    if let Some(id) = pending_of(db, workspace, writer)? {
        return Ok(id);
    }
    let opener = match writer {
        Writer::User => Opener::User,
        Writer::Space(id) => Opener::Space(id),
    };
    let target = &ReviewTarget::Workspace;
    crate::store::insert(db, workspace, target, &opener, (None, None), now)
}

/// `writer`'s pending review of the space `workspace`, which a thread it
/// opens towards that space joins; where it has none and `starts`, a new
/// one when the space is a workspace, since a review is of a workspace's
/// work.
pub fn joined(
    tx: &Write<'_>,
    workspace: &SpaceId,
    writer: &Writer,
    starts: bool,
) -> Result<Option<ReviewId>> {
    if let Some(id) = pending_of(tx, workspace, writer)? {
        return Ok(Some(id));
    }
    if !starts || !shoal_store::spaces::is_workspace(tx, workspace)? {
        return Ok(None);
    }
    start(tx, workspace, writer, UnixTime::now()).map(Some)
}

/// `writer`'s pending review of the workspace `workspace`.
pub fn pending_of(
    db: &Connection,
    workspace: &SpaceId,
    writer: &Writer,
) -> Result<Option<ReviewId>> {
    let (opener, opener_id) = columns(writer);
    Ok(db
        .query_row(
            "SELECT id FROM reviews WHERE workspace_id=?1 AND opener=?2 AND opener_id=?3
                AND state=?4",
            params![workspace, opener, opener_id, ReviewState::Pending],
            |row| row.get(0),
        )
        .optional()?)
}

/// `writer`'s pending reviews, oldest first.
pub fn pending_by(db: &Connection, writer: &Writer) -> Result<Vec<ReviewId>> {
    let (opener, opener_id) = columns(writer);
    Ok(db
        .prepare(
            "SELECT id FROM reviews WHERE opener=?1 AND opener_id=?2 AND state=?3 ORDER BY id",
        )?
        .query_map(params![opener, opener_id, ReviewState::Pending], |row| {
            row.get(0)
        })?
        .collect::<rusqlite::Result<_>>()?)
}

/// The pending reviews of the workspace `workspace`, whoever writes them.
pub fn pending_of_workspace(db: &Connection, workspace: &SpaceId) -> Result<Vec<ReviewId>> {
    Ok(db
        .prepare("SELECT id FROM reviews WHERE workspace_id=?1 AND state=?2 ORDER BY id")?
        .query_map(params![workspace, ReviewState::Pending], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Who writes review `id`, unless a reviewer does.
pub fn writer(db: &Connection, id: ReviewId) -> Result<Option<Writer>> {
    let found: Option<(OpenerKind, SpaceId)> = db
        .query_row(
            "SELECT opener,opener_id FROM reviews WHERE id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(match found {
        Some((OpenerKind::User, _)) => Some(Writer::User),
        Some((OpenerKind::Space, id)) => Some(Writer::Space(id)),
        Some((OpenerKind::Reviewer, _)) | None => None,
    })
}
