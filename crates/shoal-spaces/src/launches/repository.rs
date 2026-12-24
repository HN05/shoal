use anyhow::{Context as _, Result, ensure};
use shoal_core::launches::{self, LaunchState, SpaceRepository, shape};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::launches::Launch;
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    forge::ForgeRepo,
    git,
    model::{Repository, Workspace},
    protocol::ConfigTarget,
};

pub async fn settings_target(state: &LaunchState, launch: &Launch) -> Result<ConfigTarget> {
    if let Some(target) = shape::workspace_target(launch) {
        return Ok(target);
    }
    let repository = launch_repository(state, launch).await?;
    repository_target(launch, repository, &state.workspaces).await
}

pub async fn repository_target(
    launch: &Launch,
    repository: Option<Repository>,
    workspaces: &[Workspace],
) -> Result<ConfigTarget> {
    let Some(repository) = repository else {
        return Ok(ConfigTarget::Global);
    };
    Ok(
        match branch_workspace(workspaces, launch, &repository).await? {
            Some(workspace) => ConfigTarget::Space(SpaceSelector::Id(workspace.id)),
            None => ConfigTarget::Repository(repository.id.into()),
        },
    )
}

pub async fn launch_repository(state: &LaunchState, launch: &Launch) -> Result<Option<Repository>> {
    match named_repository(&state.repositories, launch).await {
        Some(repo) => Ok(Some(repo)),
        None => inherited_repository(state, launch).await,
    }
}

pub async fn named_repository(repos: &[Repository], launch: &Launch) -> Option<Repository> {
    let named = (launch.repository.as_deref()).or(launches::positional_repository(launch));
    let directory = launch.directory.as_deref();
    if let Some(Ok(selector)) =
        named.map(|named| crate::repository::named_in(named.to_owned(), directory))
        && let Ok(repo) = crate::repository::select(repos, selector, &shoal_git::origins()).await
    {
        return Some(repo.clone());
    }
    for item in launches::linked_items(launch) {
        if let Ok(Some(repo)) =
            crate::repository::registered_for_item(repos, item, &shoal_git::origins()).await
        {
            return Some(repo.clone());
        }
    }
    None
}

/// None below another machine's space in a repository this machine has not
/// registered, which no other repository stands in for.
pub async fn inherited_repository(
    state: &LaunchState,
    launch: &Launch,
) -> Result<Option<Repository>> {
    let repos = &state.repositories;
    let id = match &state.parent {
        SpaceRepository::Registered(id) => Some(id.clone()),
        SpaceRepository::Unregistered => None,
        SpaceRepository::Without => directory_repository(launch, repos, &state.workspaces).await?,
    };
    Ok(id.and_then(|id| repos.iter().find(|repo| repo.id == id).cloned()))
}

pub async fn directory_repository(
    launch: &Launch,
    repos: &[Repository],
    workspaces: &[Workspace],
) -> Result<Option<RepositoryId>> {
    let Some(directory) = &launch.directory else {
        return Ok(None);
    };
    let Some(root) = shoal_git::containing_worktree(directory).await else {
        return Ok(None);
    };
    Ok(crate::repository::at_root(&root, repos, workspaces).cloned())
}

async fn branch_workspace(
    workspaces: &[Workspace],
    launch: &Launch,
    repo: &Repository,
) -> Result<Option<Workspace>> {
    let Some(branch) = &launch.branch else {
        return Ok(None);
    };
    owning_workspace(workspaces, repo, branch).await
}

pub async fn ensure_link_in(repo: &Repository, linked: Option<&ForgeRepo>) -> Result<()> {
    let remote = unless_removed(repo, shoal_git::origin_url(&repo.path))
        .await?
        .context("forge lookup needs an origin remote")?;
    ensure!(
        linked.is_some_and(|linked| linked.is_remote(&remote)),
        "link belongs to a different repository"
    );
    Ok(())
}

async fn owning_workspace(
    workspaces: &[Workspace],
    repo: &Repository,
    name: &str,
) -> Result<Option<Workspace>> {
    let remote = read_branches(repo, git::remote_branch(&repo.path, name)).await?;
    let workspaces = launches::workspace::repository_workspaces(workspaces, repo);
    Ok(launches::on_branch(&workspaces, name, remote.as_ref()).cloned())
}

/// A failed read names the repository by its ID, which a retry of the start or
/// of the removal accepts.
pub async fn read_branches<T>(
    repo: &Repository,
    read: impl Future<Output = Result<T>>,
) -> Result<T> {
    let read = async {
        read.await.with_context(|| {
            let name = repo.display_name();
            format!("read the branches of repository {name} ({})", repo.id)
        })
    };
    unless_removed(repo, read).await
}

/// A start reads its repository's checkout before it asks for the workspace,
/// and `shoal repo rm` may take the checkout meanwhile.
pub async fn unless_removed<T>(
    repo: &Repository,
    read: impl Future<Output = Result<T>>,
) -> Result<T> {
    let error = match read.await {
        Ok(read) => return Ok(read),
        Err(error) => error,
    };
    if crate::fsutil::off_runtime::try_exists(&repo.path)
        .await
        .unwrap_or(true)
    {
        return Err(error);
    }
    let message = format!(
        "repository {} ({}) was removed",
        repo.display_name(),
        repo.id
    );
    Err(crate::refusal::Refusal::new(crate::refusal::Reason::NotFound, message).into())
}

#[cfg(test)]
pub(in crate::launches) mod fixtures;
#[cfg(test)]
mod tests;
