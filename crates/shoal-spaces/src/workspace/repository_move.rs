//! What a move of a repository's directory changes of its workspaces: the
//! reconciling state that holds them while it moves, the state each returns
//! to, and the paths they record.
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_store::Write;
use shoal_store::transitions::Transition;

use super::lifecycle::{move_keeping_error, move_space_to as move_to};
use crate::state::WorkspaceState::{self, Failed, Ready, Reconciling};

/// Hold each workspace of the repository `id`, whose directory moves, as
/// reconciling, refusing one another operation holds.
pub fn reconcile(tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
    for workspace in worked_in(tx, id) {
        // A failed workspace keeps its error, which the restore returns it with.
        match move_keeping_error(tx, &workspace, &[Ready, Failed], Reconciling)? {
            Transition::Moved | Transition::Gone => {}
            Transition::Stale(state) => {
                bail!("a workspace of the repository is {state}; wait for it to finish")
            }
        }
    }
    Ok(())
}

/// The worktrees of the repository `id` that a space works in, whose
/// state the move restores through that space.
fn worked_in(tx: &Write<'_>, id: &RepositoryId) -> Vec<WorktreeId> {
    let state = tx.state();
    (workspace_ids(tx, id).into_iter())
        .filter(|worktree| {
            shoal_store::spaces::working_in(&state, worktree)
                .next()
                .is_some()
        })
        .collect()
}

/// The worktrees of the repository `id`.
fn workspace_ids(tx: &Write<'_>, id: &RepositoryId) -> Vec<WorktreeId> {
    let state = tx.state();
    (shoal_store::spaces::workspace_rows_of(&state, id).into_iter())
        .map(|workspace| workspace.id.clone())
        .collect()
}

/// Return the workspace `id`, whose repository's directory moved, to
/// `state`. A daemon restart quarantined it as failed meanwhile, with an
/// error that no longer applies once it is ready.
pub fn restore(tx: &Write<'_>, id: &SpaceId, state: WorkspaceState) -> Result<()> {
    let from = [Reconciling, Failed];
    let moved = match state {
        Ready => move_to(tx, id, &from, state, None)?,
        state => match shoal_store::spaces::worktree_of(&tx.state(), id) {
            Some(worktree) => move_keeping_error(tx, &worktree, &from, state)?,
            None => Transition::Gone,
        },
    };
    match moved {
        // A workspace another operation took since is that operation's.
        Transition::Moved | Transition::Stale(_) | Transition::Gone => Ok(()),
    }
}

/// Point the worktrees and kept files of the workspaces of the repository
/// `id` inside `source`, its directory that moved, at `destination`.
pub fn rebase_paths(
    tx: &Write<'_>,
    id: &RepositoryId,
    source: &Path,
    destination: &Path,
) -> Result<()> {
    rebase_worktrees(tx, id, source, destination)?;
    crate::workspace_files::rebase(tx, id, source, destination)
}

/// Point the worktrees and Git directories the workspaces of the
/// repository `id` record inside `source` at `destination`.
fn rebase_worktrees(
    tx: &Write<'_>,
    id: &RepositoryId,
    source: &Path,
    destination: &Path,
) -> Result<()> {
    for workspace in workspace_ids(tx, id) {
        crate::spaces::records::update_worktree(tx, &workspace, |row| {
            row.path = rebased(&row.path, source, destination);
            if let Some(git_dir) = row.git_dir() {
                let git_dir = rebased(git_dir, source, destination);
                row.set_git_dir(git_dir);
            }
        });
    }
    Ok(())
}

/// `path` at the same place inside `destination` as it lies inside
/// `source`, or unchanged when it lies outside.
fn rebased(path: &Path, source: &Path, destination: &Path) -> PathBuf {
    match path.strip_prefix(source) {
        Ok(inside) if inside.as_os_str().is_empty() => destination.to_owned(),
        Ok(inside) => destination.join(inside),
        Err(_) => path.to_owned(),
    }
}

#[cfg(test)]
mod tests;
