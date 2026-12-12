//! Whether what a new workspace takes is free: its branch, the name of its
//! directory, and its path apart from where a repository directory moves.
use shoal_store::State;
use std::{
    collections::HashSet,
    ffi::OsStr,
    path::{Path, PathBuf},
};

use anyhow::{Result, ensure};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names;

use crate::refusal::{Reason, Refusal};

/// Unique across every repository's workspaces, each cut to the longest
/// name allowed.
pub fn free_directory(state: &State, base: &str) -> String {
    let taken: HashSet<&OsStr> = (shoal_store::spaces::workspace_rows(state))
        .filter_map(|workspace| workspace.path.file_name())
        .collect();
    let free = (1_u64..)
        .map(|suffix| space_names::suffixed_directory(base, suffix))
        .find(|candidate| !taken.contains(OsStr::new(candidate)));
    free.expect("an unused suffix exists")
}

/// Refuses a directory Shoal named for a new workspace when another
/// workspace's directory took its name since, as a start in another
/// repository may have done.
pub fn ensure_directory_free(state: &State, path: &Path) -> Result<()> {
    let name = path.file_name().unwrap_or_default();
    let taken = shoal_store::spaces::workspace_rows(state)
        .any(|workspace| workspace.path.file_name() == Some(name));
    ensure!(
        !taken,
        "another workspace took the directory name {} meanwhile; run the command again",
        name.to_string_lossy()
    );
    Ok(())
}

/// A failed move deletes its destination, one of `destinations`.
pub fn ensure_path_outside_moves(destinations: &[PathBuf], path: &Path) -> Result<()> {
    for destination in destinations {
        ensure!(
            !path.starts_with(destination) && !destination.starts_with(path),
            "workspace path overlaps {}, where a repository directory is moving",
            destination.display()
        );
    }
    Ok(())
}

/// Checked in a transaction, before inserting a workspace or reserving a
/// rename.
pub fn ensure_branch_available(
    state: &State,
    repository_id: &RepositoryId,
    branch: Option<&str>,
    except_id: Option<&SpaceId>,
) -> Result<()> {
    let Some(branch) = branch else {
        return Ok(());
    };
    let owner = (shoal_store::spaces::workspace_rows_of(state, repository_id).into_iter())
        .filter(|workspace| {
            let worker = shoal_store::spaces::worker(state, workspace).map(|space| &space.id);
            worker.is_none() || worker != except_id
        })
        .find(|workspace| {
            workspace
                .branch()
                .is_some_and(|owned| owned.as_str() == branch)
        });
    if let Some(space) = owner.and_then(|owner| shoal_store::spaces::worker(state, owner)) {
        let owner = space_names::label(space.number.unwrap_or_default(), &space.record.name);
        return Err(Refusal::new(
            Reason::NameTaken,
            format!("branch is already owned by workspace {owner}"),
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
