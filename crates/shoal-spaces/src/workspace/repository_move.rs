use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId, worktree_ids::WorktreeId};
use shoal_store::Write;
use shoal_store::transitions::Transition;

use super::lifecycle::{move_keeping_error, move_space_to as move_to};
use crate::state::WorkspaceState::{self, Failed, Ready, Reconciling};

pub fn reconcile(tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
    let (worked, held): (Vec<_>, Vec<_>) = (shoal_store::spaces::worktree_ids_of(&tx.state(), id))
        .into_iter()
        .partition(|worktree| is_worked_in(tx, worktree));
    // A held worktree stays as it is: the move restores states by the space
    // working in each worktree, and the repository's moving state refuses
    // new lifecycle operations on any of its worktrees.
    for worktree in held {
        ensure_idle(tx, &worktree)?;
    }
    for workspace in worked {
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

fn is_worked_in(tx: &Write<'_>, worktree: &WorktreeId) -> bool {
    shoal_store::spaces::working_in(&tx.state(), worktree)
        .next()
        .is_some()
}

fn ensure_idle(tx: &Write<'_>, worktree: &WorktreeId) -> Result<()> {
    let state = shoal_store::spaces::worktree_row(&tx.state(), worktree).map(|row| row.state);
    match state {
        None | Some(Ready | Failed) => Ok(()),
        Some(state) => bail!("a held worktree of the repository is {state}; wait for it to finish"),
    }
}

/// A daemon restart may have quarantined the workspace as failed meanwhile,
/// with an error that no longer applies once it is ready.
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

pub fn rebase_paths(
    tx: &Write<'_>,
    id: &RepositoryId,
    source: &Path,
    destination: &Path,
) -> Result<()> {
    rebase_worktrees(tx, id, source, destination)?;
    crate::workspace_files::rebase(tx, id, source, destination)
}

fn rebase_worktrees(
    tx: &Write<'_>,
    id: &RepositoryId,
    source: &Path,
    destination: &Path,
) -> Result<()> {
    let worktrees = shoal_store::spaces::worktree_ids_of(&tx.state(), id);
    for worktree in worktrees {
        crate::spaces::records::update_worktree(tx, &worktree, |row| {
            row.path = rebased(&row.path, source, destination);
            if let Some(git_dir) = row.git_dir() {
                let git_dir = rebased(git_dir, source, destination);
                row.set_git_dir(git_dir);
            }
        });
    }
    Ok(())
}

fn rebased(path: &Path, source: &Path, destination: &Path) -> PathBuf {
    match path.strip_prefix(source) {
        Ok(inside) if inside.as_os_str().is_empty() => destination.to_owned(),
        Ok(inside) => destination.join(inside),
        Err(_) => path.to_owned(),
    }
}

#[cfg(test)]
mod tests;
