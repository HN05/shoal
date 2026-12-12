//! Which checkpoints are kept: those that have not expired, a worktree's
//! starting checkpoint, which lasts as long as the worktree, and the
//! removal checkpoint a restore still creates the worktree from.
use anyhow::Result;
use shoal_ids::checkpoint_numbers::CheckpointNumber;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_store::{Read, State, Write};
use std::collections::BTreeMap;

use super::rows;
use crate::model::Checkpoint;
use crate::time::UnixTime;
use crate::workspace::creation::restored_checkpoint;

/// Whether `checkpoint` is kept at `now`, while its worktree pins the
/// checkpoints `pinned`.
fn kept(checkpoint: &Checkpoint, now: UnixTime, pinned: &[CheckpointNumber]) -> bool {
    checkpoint.expires_at > now || pinned.contains(&checkpoint.number)
}

/// The checkpoints the worktree `id` keeps however old they are: its
/// starting checkpoint, and the one a pending restore creates it from.
fn pinned(state: &State, id: &WorktreeId) -> Result<Vec<CheckpointNumber>> {
    let Some(worktree) = shoal_store::spaces::worktree_row(state, id) else {
        return Ok(Vec::new());
    };
    let starting = (worktree.record.copy.as_ref()).map(|copy| copy.starting_checkpoint);
    let restoring = match shoal_store::spaces::worker(state, worktree) {
        Some(worker) => restored_checkpoint(state, &worker.id)?,
        None => None,
    };
    Ok(starting.into_iter().chain(restoring).collect())
}

/// The checkpoints of the worktree `id` it keeps, oldest first.
fn of_worktree(db: &Read<'_>, id: &WorktreeId) -> Result<Vec<Checkpoint>> {
    let pinned = pinned(db.state(), id)?;
    let now = UnixTime::now();
    Ok((rows::of_worktree(db.state(), id).into_iter())
        .filter(|checkpoint| kept(checkpoint, now, &pinned))
        .collect())
}

/// Oldest first.
pub fn worktree_checkpoints(db: &Read<'_>, worktree_id: &WorktreeId) -> Result<Vec<Checkpoint>> {
    of_worktree(db, worktree_id)
}

pub fn latest(db: &Read<'_>, worktree_id: &WorktreeId) -> Result<Option<Checkpoint>> {
    Ok(of_worktree(db, worktree_id)?.pop())
}

/// The kept checkpoint `number` of the worktree `worktree_id`.
pub(in crate::workspace) fn find(
    db: &Read<'_>,
    worktree_id: &WorktreeId,
    number: CheckpointNumber,
) -> Result<Option<Checkpoint>> {
    let found = rows::get(db.state(), worktree_id, number);
    let pinned = pinned(db.state(), worktree_id)?;
    Ok(found.filter(|checkpoint| kept(checkpoint, UnixTime::now(), &pinned)))
}

/// The kept checkpoints of the worktree `worktree_id` after `after`,
/// oldest first.
pub(super) fn after(
    db: &Read<'_>,
    worktree_id: &WorktreeId,
    after: CheckpointNumber,
) -> Result<Vec<Checkpoint>> {
    let mut checkpoints = of_worktree(db, worktree_id)?;
    checkpoints.retain(|checkpoint| checkpoint.number > after);
    Ok(checkpoints)
}

/// Deletes the repository's checkpoints that are no longer kept, and those
/// of a worktree that neither exists nor has a removal record.
pub(super) fn delete_expired(tx: &Write<'_>, repository_id: &RepositoryId) -> Result<()> {
    let state = tx.state();
    let now = UnixTime::now();
    let checkpoints = rows::of_repository(&state, repository_id);
    for (worktree, checkpoints) in by_worktree(checkpoints) {
        let owned = owned(&state, &worktree);
        // An owned checkpoint that has not expired is kept whatever is pinned.
        let expired = (checkpoints.iter()).any(|checkpoint| checkpoint.expires_at <= now);
        let pinned = match owned && expired {
            true => pinned(&state, &worktree)?,
            false => Vec::new(),
        };
        for checkpoint in checkpoints {
            if forgotten(&checkpoint, owned, now, &pinned) {
                rows::forget(tx, &worktree, checkpoint.number);
            }
        }
    }
    Ok(())
}

fn by_worktree(checkpoints: Vec<Checkpoint>) -> BTreeMap<WorktreeId, Vec<Checkpoint>> {
    let mut grouped = BTreeMap::<WorktreeId, Vec<Checkpoint>>::new();
    for checkpoint in checkpoints {
        let worktree = checkpoint.worktree_id.clone();
        grouped.entry(worktree).or_default().push(checkpoint);
    }
    grouped
}

/// Whether the worktree `id` exists, or a removal record keeps its
/// removal checkpoint, either of which owns its checkpoints.
pub(super) fn owned(state: &State, id: &WorktreeId) -> bool {
    shoal_store::spaces::worktree_row(state, id).is_some()
        || crate::restore::records::keeps_worktree(state, id)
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
