//! Which checkpoints are kept: those that have not expired, a workspace's
//! starting checkpoint, which lasts as long as the workspace, and the
//! removal checkpoint a restore still creates the worktree from.
use anyhow::Result;
use rusqlite::Connection;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{Read, Write};
use std::collections::BTreeMap;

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
fn pinned(db: &Read<'_>, id: &SpaceId) -> Result<Vec<CheckpointNumber>> {
    let stored = shoal_store::workspace_records::stored(db, id)?;
    let starting = (stored.and_then(|stored| stored.copy)).map(|copy| copy.starting_checkpoint);
    let restoring = restored_checkpoint(db, id)?;
    Ok(starting.into_iter().chain(restoring).collect())
}

/// The checkpoints of the workspace `id` it keeps, oldest first.
fn of_workspace(db: &Read<'_>, id: &SpaceId) -> Result<Vec<Checkpoint>> {
    let pinned = pinned(db, id)?;
    let now = UnixTime::now();
    Ok((rows::of_workspace(db.state(), id).into_iter())
        .filter(|checkpoint| kept(checkpoint, now, &pinned))
        .collect())
}

/// Oldest first.
pub fn workspace_checkpoints(db: &Read<'_>, workspace_id: &SpaceId) -> Result<Vec<Checkpoint>> {
    of_workspace(db, workspace_id)
}

pub fn latest(db: &Read<'_>, workspace_id: &SpaceId) -> Result<Option<Checkpoint>> {
    Ok(of_workspace(db, workspace_id)?.pop())
}

/// The kept checkpoint `number` of the workspace `workspace_id`.
pub(in crate::workspace) fn find(
    db: &Read<'_>,
    workspace_id: &SpaceId,
    number: CheckpointNumber,
) -> Result<Option<Checkpoint>> {
    let found = rows::get(db.state(), workspace_id, number);
    let pinned = pinned(db, workspace_id)?;
    Ok(found.filter(|checkpoint| kept(checkpoint, UnixTime::now(), &pinned)))
}

/// The kept checkpoints of the workspace `workspace_id` after `after`,
/// oldest first.
pub(super) fn after(
    db: &Read<'_>,
    workspace_id: &SpaceId,
    after: CheckpointNumber,
) -> Result<Vec<Checkpoint>> {
    let mut checkpoints = of_workspace(db, workspace_id)?;
    checkpoints.retain(|checkpoint| checkpoint.number > after);
    Ok(checkpoints)
}

/// Deletes the repository's checkpoints that are no longer kept, and those
/// that neither a workspace nor a removal record owns.
pub(super) fn delete_expired(tx: &Write<'_>, repository_id: &RepositoryId) -> Result<()> {
    let db = tx.read();
    let now = UnixTime::now();
    let checkpoints = rows::of_repository(db.state(), repository_id);
    for (workspace, checkpoints) in by_workspace(checkpoints) {
        let owned = owned(&db, &workspace)?;
        // An owned checkpoint that has not expired is kept whatever is pinned.
        let expired = (checkpoints.iter()).any(|checkpoint| checkpoint.expires_at <= now);
        let pinned = match owned && expired {
            true => pinned(&db, &workspace)?,
            false => Vec::new(),
        };
        for checkpoint in checkpoints {
            if forgotten(&checkpoint, owned, now, &pinned) {
                rows::forget(tx, &workspace, checkpoint.number);
            }
        }
    }
    Ok(())
}

fn by_workspace(checkpoints: Vec<Checkpoint>) -> BTreeMap<SpaceId, Vec<Checkpoint>> {
    let mut grouped = BTreeMap::<SpaceId, Vec<Checkpoint>>::new();
    for checkpoint in checkpoints {
        let workspace = checkpoint.workspace_id.clone();
        grouped.entry(workspace).or_default().push(checkpoint);
    }
    grouped
}

/// Whether a workspace or a removal record owns the checkpoints of `id`.
pub(super) fn owned(db: &Connection, id: &SpaceId) -> Result<bool> {
    shoal_store::exists(
        db,
        "SELECT 1 FROM workspaces WHERE id=?1
         UNION ALL SELECT 1 FROM removed_spaces WHERE space_id=?1",
        [id],
    )
}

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
