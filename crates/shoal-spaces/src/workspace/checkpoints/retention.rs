//! Which checkpoints are kept: those that have not expired, a workspace's
//! starting checkpoint, which lasts as long as the workspace, and the
//! removal checkpoint a restore still creates the worktree from.
use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::Write;

use super::rows;
use crate::model::Checkpoint;
use crate::time::UnixTime;
use crate::workspace::creation::restored_checkpoint;

/// Whether `checkpoint` is kept at `now`, while its workspace pins the
/// checkpoints `pinned`.
fn kept(checkpoint: &Checkpoint, now: UnixTime, pinned: &[CheckpointNumber]) -> bool {
    checkpoint.expires_at > now || pinned.contains(&checkpoint.number)
}

/// The checkpoints the workspace `id` keeps however old they are: its
/// starting checkpoint, and the one a pending restore creates it from.
fn pinned(db: &Connection, id: &SpaceId) -> Result<Vec<CheckpointNumber>> {
    let starting: Option<CheckpointNumber> = db
        .query_row(
            "SELECT starting_checkpoint FROM workspaces WHERE id=?1",
            [id],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    let restoring = restored_checkpoint(db, id)?;
    Ok(starting.into_iter().chain(restoring).collect())
}

/// The checkpoints of the workspace `id` it keeps, oldest first.
fn of_workspace(db: &Connection, id: &SpaceId) -> Result<Vec<Checkpoint>> {
    let pinned = pinned(db, id)?;
    let now = UnixTime::now();
    let checkpoints: Vec<Checkpoint> = db
        .prepare_cached(&format!(
            "SELECT {} FROM checkpoints WHERE workspace_id=?1 ORDER BY number",
            rows::columns("checkpoints")
        ))?
        .query_map([id], rows::checkpoint)?
        .collect::<rusqlite::Result<_>>()?;
    Ok((checkpoints.into_iter())
        .filter(|checkpoint| kept(checkpoint, now, &pinned))
        .collect())
}

/// Oldest first.
pub fn workspace_checkpoints(db: &Connection, workspace_id: &SpaceId) -> Result<Vec<Checkpoint>> {
    of_workspace(db, workspace_id)
}

pub fn latest(db: &Connection, workspace_id: &SpaceId) -> Result<Option<Checkpoint>> {
    Ok(of_workspace(db, workspace_id)?.pop())
}

/// The kept checkpoint `number` of the workspace `workspace_id`.
pub(in crate::workspace) fn find(
    db: &Connection,
    workspace_id: &SpaceId,
    number: CheckpointNumber,
) -> Result<Option<Checkpoint>> {
    let found = db
        .query_row(
            &format!(
                "SELECT {} FROM checkpoints WHERE workspace_id=?1 AND number=?2",
                rows::columns("checkpoints")
            ),
            params![workspace_id, number],
            rows::checkpoint,
        )
        .optional()?;
    let pinned = pinned(db, workspace_id)?;
    Ok(found.filter(|checkpoint| kept(checkpoint, UnixTime::now(), &pinned)))
}

/// The kept checkpoints of the workspace `workspace_id` after `after`,
/// oldest first.
pub(super) fn after(
    db: &Connection,
    workspace_id: &SpaceId,
    after: CheckpointNumber,
) -> Result<Vec<Checkpoint>> {
    let mut checkpoints = of_workspace(db, workspace_id)?;
    checkpoints.retain(|checkpoint| checkpoint.number > after);
    Ok(checkpoints)
}

/// Deletes the repository's checkpoints that are no longer kept, and those
/// that neither a workspace nor a removal record owns.
pub(super) fn delete_expired(db: &Write<'_>, repository_id: &RepositoryId) -> Result<()> {
    let candidates: Vec<(Checkpoint, bool)> = db
        .prepare(&format!(
            "SELECT {}, {OWNED} AS owned FROM checkpoints
                WHERE repository_id=?1 AND (expires_at <= unixepoch() OR NOT {OWNED})",
            rows::columns("checkpoints")
        ))?
        .query_map([repository_id], |row| {
            Ok((rows::checkpoint(row)?, row.get("owned")?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let now = UnixTime::now();
    for (checkpoint, owned) in candidates {
        let pinned = match owned {
            true => pinned(db, &checkpoint.workspace_id)?,
            false => Vec::new(),
        };
        if forgotten(&checkpoint, owned, now, &pinned) {
            db.execute(
                "DELETE FROM checkpoints WHERE workspace_id=?1 AND number=?2",
                params![checkpoint.workspace_id, checkpoint.number],
            )?;
        }
    }
    Ok(())
}

/// Whether a checkpoint's workspace or removal record owns it.
const OWNED: &str = "(checkpoints.workspace_id IN (SELECT id FROM workspaces)
    OR checkpoints.workspace_id IN (SELECT space_id FROM removed_spaces))";

/// Whether cleanup forgets `checkpoint`: one nothing owns, or one its
/// owner no longer keeps at `now`.
fn forgotten(
    checkpoint: &Checkpoint,
    owned: bool,
    now: UnixTime,
    pinned: &[CheckpointNumber],
) -> bool {
    !owned || !kept(checkpoint, now, pinned)
}

#[cfg(test)]
mod tests;
