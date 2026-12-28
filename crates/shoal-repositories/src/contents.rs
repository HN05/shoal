use std::collections::BTreeSet;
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

pub fn repository_spaces(state: &State, repository_id: &RepositoryId) -> Vec<SpaceId> {
    let spaces = (store::spaces::facts_of_repository(state, repository_id).into_iter())
        .map(|space| (SpaceName::from(space.name), space.id))
        .collect();
    by_name(spaces)
}

/// The spaces of the repository and those below them, whichever repository
/// they are of, which go with them.
pub fn spaces_removed_with(state: &State, repository_id: &RepositoryId) -> BTreeSet<SpaceId> {
    (repository_spaces(state, repository_id).iter())
        .flat_map(|id| store::tree::subtree(state, id))
        .collect()
}

fn by_name(mut spaces: Vec<(SpaceName, SpaceId)>) -> Vec<SpaceId> {
    spaces.sort();
    spaces.into_iter().map(|(_, id)| id).collect()
}

pub fn repository_has_executions(state: &State, repository_id: &RepositoryId) -> bool {
    let workspaces = repository_workspaces(state, repository_id);
    (workspaces.iter()).any(|id| !store::executions::of_space(state, id).is_empty())
}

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

fn repository_workspaces(state: &State, repository_id: &RepositoryId) -> Vec<SpaceId> {
    (store::spaces::facts_of_repository(state, repository_id).into_iter())
        .filter(|space| space.worktree)
        .map(|space| space.id)
        .collect()
}

pub fn checkout_within(state: &State, directory: &Path) -> Option<PathBuf> {
    let workspaces = store::spaces::worktree_paths(state);
    let checkouts = store::repositories(state).into_iter().map(|repo| repo.path);
    checkouts
        .chain(workspaces)
        .find(|path| path.starts_with(directory))
}

#[cfg(test)]
mod tests;
