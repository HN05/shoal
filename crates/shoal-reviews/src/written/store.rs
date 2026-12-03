//! The rows of reviews the user or a space writes, each operation in the
//! caller's connection or transaction.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{threads::Sender, time::UnixTime};
use shoal_store::Write;
use shoal_store::transitions::Transition;

use shoal_refs::CommitId;

use super::Writer;
use crate::reviews::{ReviewId, ReviewState, ReviewTarget, Verdict};
use crate::store::{Opener, ReviewLifecycle, change_record};

/// The columns that name a writer: who writes, and the space that does,
/// space 0 for the user.
fn columns(writer: &Writer) -> (Sender, SpaceId) {
    match writer {
        Writer::User => (Sender::User, SpaceId::root()),
        Writer::Space(id) => (Sender::Space, id.clone()),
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
    crate::store::insert(db, workspace, target, &opener, ReviewState::Pending, now)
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

/// Who writes review `id`, unless Shoal's reviewer does.
pub fn writer(db: &Connection, id: ReviewId) -> Result<Option<Writer>> {
    let found: Option<(Sender, Option<SpaceId>)> = db
        .query_row(
            "SELECT opener,opener_id FROM reviews WHERE id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    Ok(match found {
        Some((Sender::User, _)) => Some(Writer::User),
        Some((Sender::Space, Some(id))) => Some(Writer::Space(id)),
        _ => None,
    })
}

/// What submitting a review records: the commit it covers and the one that
/// commit is compared with, its summary and verdict.
pub struct Submitted<'a> {
    pub head: &'a CommitId,
    pub base: &'a CommitId,
    pub summary: Option<&'a str>,
    pub verdict: Verdict,
}

/// End pending review `id` as `submitted`, finished.
pub fn submit(
    db: &Write<'_>,
    id: ReviewId,
    submitted: &Submitted<'_>,
    now: UnixTime,
) -> Result<Transition<ReviewState>> {
    let moved =
        ReviewLifecycle::transition(db, &id, &[ReviewState::Pending], ReviewState::Finished)?;
    if moved == Transition::Moved {
        db.execute(
            "UPDATE reviews SET verdict=?2 WHERE id=?1",
            params![id, submitted.verdict],
        )?;
        change_record(db, id, |record| {
            record.head = Some(submitted.head.clone());
            record.base = Some(submitted.base.clone());
            record.summary = submitted.summary.map(str::to_owned);
            record.ended_at = Some(now);
        })?;
    }
    Ok(moved)
}

/// End pending review `id` as cancelled.
pub fn cancel(db: &Write<'_>, id: ReviewId, now: UnixTime) -> Result<Transition<ReviewState>> {
    let moved =
        ReviewLifecycle::transition(db, &id, &[ReviewState::Pending], ReviewState::Cancelled)?;
    if moved == Transition::Moved {
        change_record(db, id, |record| record.ended_at = Some(now))?;
    }
    Ok(moved)
}
