//! What Shoal records inside a registered repository.
use std::path::{Path, PathBuf};

use anyhow::Result;
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::model::Execution;
use shoal_protocol::space_names::SpaceName;
use shoal_store as store;
use shoal_store::State;

pub fn repository_has_spaces(state: &State, repository_id: &RepositoryId) -> bool {
    !store::spaces::facts_of_repository(state, repository_id).is_empty()
}

/// The IDs of the repository's spaces, workspaces and chats, by name.
pub fn repository_spaces(state: &State, repository_id: &RepositoryId) -> Vec<SpaceId> {
    let spaces = (store::spaces::facts_of_repository(state, repository_id).into_iter())
        .map(|space| (SpaceName::from(space.name), space.id))
        .collect();
    by_name(spaces)
}

/// The IDs of `spaces`, each with its name, by name and then by ID.
fn by_name(mut spaces: Vec<(SpaceName, SpaceId)>) -> Vec<SpaceId> {
    spaces.sort();
    spaces.into_iter().map(|(_, id)| id).collect()
}

/// Whether any workspace of the repository has a tracked execution.
pub fn repository_has_executions(state: &State, repository_id: &RepositoryId) -> bool {
    let workspaces = repository_workspaces(state, repository_id);
    (workspaces.iter()).any(|id| !store::executions::of_space(state, id).is_empty())
}

/// The executions running in the workspaces of repository `repository_id`.
pub fn repository_executions(
    state: &State,
    repository_id: &RepositoryId,
) -> Result<Vec<Execution>> {
    let mut executions = Vec::new();
    for id in repository_workspaces(state, repository_id) {
        executions.extend(store::executions(state, &id)?);
    }
    Ok(executions)
}

/// The workspaces of repository `repository_id`.
fn repository_workspaces(state: &State, repository_id: &RepositoryId) -> Vec<SpaceId> {
    (store::spaces::facts_of_repository(state, repository_id).into_iter())
        .filter(|space| space.worktree)
        .map(|space| space.id)
        .collect()
}

/// A recorded checkout or workspace that lies in `directory`.
pub fn checkout_within(state: &State, directory: &Path) -> Option<PathBuf> {
    let workspaces = store::spaces::worktree_paths(state);
    let checkouts = store::repositories(state).into_iter().map(|repo| repo.path);
    checkouts
        .chain(workspaces)
        .find(|path| path.starts_with(directory))
}

#[cfg(test)]
mod tests;
