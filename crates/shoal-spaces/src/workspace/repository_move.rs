//! What a move of a repository's directory changes of its workspaces: the
//! reconciling state that holds them while it moves, the state each returns
//! to, and the paths they record.
use std::path::Path;

use anyhow::{Result, bail};
use rusqlite::params;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_store::Write;
use shoal_store::transitions::Transition;

use super::lifecycle::{move_keeping_error, move_to};
use crate::state::WorkspaceState::{self, Failed, Ready, Reconciling};

/// Hold each workspace of the repository `id`, whose directory moves, as
/// reconciling, refusing one another operation holds.
pub fn reconcile(tx: &Write<'_>, id: &RepositoryId) -> Result<()> {
    let workspaces = tx
        .prepare("SELECT id FROM spaces JOIN workspaces USING(id) WHERE repository_id=?1")?
        .query_map([id], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<SpaceId>>>()?;
    for workspace in workspaces {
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

/// Return the workspace `id`, whose repository's directory moved, to
/// `state`. A daemon restart quarantined it as failed meanwhile, with an
/// error that no longer applies once it is ready.
pub fn restore(tx: &Write<'_>, id: &SpaceId, state: WorkspaceState) -> Result<()> {
    let from = [Reconciling, Failed];
    let moved = match state {
        Ready => move_to(tx, id, &from, state, None)?,
        state => move_keeping_error(tx, id, &from, state)?,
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
    let recorded = tx
        .prepare(
            "SELECT id,path,git_dir FROM spaces JOIN workspaces USING(id) WHERE repository_id=?1",
        )?
        .query_map([id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<Vec<(SpaceId, String, Option<String>)>>>()?;
    for (workspace, path, git_dir) in recorded {
        tx.execute(
            "UPDATE workspaces SET path=?2,git_dir=?3 WHERE id=?1",
            params![
                workspace,
                rebased(&path, source, destination),
                git_dir.map(|git_dir| rebased(&git_dir, source, destination)),
            ],
        )?;
        crate::spaces::records::put_records(tx, &workspace)?;
    }
    Ok(())
}

/// `path` at the same place inside `destination` as it lies inside
/// `source`, or unchanged when it lies outside.
fn rebased(path: &str, source: &Path, destination: &Path) -> String {
    match Path::new(path).strip_prefix(source) {
        Ok(inside) if inside.as_os_str().is_empty() => destination.to_string_lossy().into_owned(),
        Ok(inside) => destination.join(inside).to_string_lossy().into_owned(),
        Err(_) => path.to_owned(),
    }
}

#[cfg(test)]
mod tests;
