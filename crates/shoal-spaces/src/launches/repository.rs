//! The registered repository a launch starts in, and the target whose
//! settings decide its space, which reading checkouts' origins and branches
//! through Git finds: the repository it names or links, else the one it
//! inherits from its parent or the checkout it was started in.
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

/// The target whose settings' modes decide the space of `launch`, from
/// what `state` holds: that of [`workspace_target`], else of
/// [`repository_target`] in the repository [`launch_repository`] finds.
pub async fn settings_target(state: &LaunchState, launch: &Launch) -> Result<ConfigTarget> {
    if let Some(target) = shape::workspace_target(launch) {
        return Ok(target);
    }
    let repository = launch_repository(state, launch).await?;
    repository_target(launch, repository, &state.workspaces).await
}

/// The target whose settings' modes decide the space of `launch`, which
/// names no existing workspace, in `repository`: the one of `workspaces`
/// that already has the branch it names, which it goes into as `--in`
/// does, else `repository`, else the global config. Only a launch that
/// names a branch reads `workspaces`.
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

/// The registered repository `launch` starts in, from what `state` holds:
/// the one it names or links, else the one it inherits.
pub async fn launch_repository(state: &LaunchState, launch: &Launch) -> Result<Option<Repository>> {
    match named_repository(&state.repositories, launch).await {
        Some(repo) => Ok(Some(repo)),
        None => inherited_repository(state, launch).await,
    }
}

/// The repository among `repos` that `launch` names, else the one an issue
/// or item URL it names belongs to.
pub async fn named_repository(repos: &[Repository], launch: &Launch) -> Option<Repository> {
    let named = (launch.repository.as_deref()).or(launches::positional_repository(launch));
    let directory = launch.directory.as_deref();
    if let Some(Ok(selector)) =
        named.map(|named| crate::repository::named_in(named.to_owned(), directory))
        && let Ok(repo) =
            crate::repository::select(repos, selector, &shoal_core::git::origins()).await
    {
        return Some(repo.clone());
    }
    for item in launches::linked_items(launch) {
        if let Ok(Some(repo)) =
            crate::repository::registered_for_item(repos, item, &shoal_core::git::origins()).await
        {
            return Some(repo.clone());
        }
    }
    None
}

/// The repository among those `state` holds that `launch`, naming none,
/// inherits: that of the space it goes below, which a child shares, else
/// that of the checkout or worktree the start was made in; none below
/// another machine's space in a repository this machine has not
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

/// The ID of the repository among `repos` of the checkout or worktree the
/// start of `launch` was made in, or of one of `workspaces` there.
pub async fn directory_repository(
    launch: &Launch,
    repos: &[Repository],
    workspaces: &[Workspace],
) -> Result<Option<RepositoryId>> {
    let Some(directory) = &launch.directory else {
        return Ok(None);
    };
    let Some(root) = shoal_core::git::containing_worktree(directory).await else {
        return Ok(None);
    };
    Ok(crate::repository::at_root(&root, repos, workspaces).cloned())
}

/// The one of `workspaces` in `repo` that already has the branch `launch`
/// names, if any.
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

/// Refuse a link that is not of `repo`, the repository of its checkout's
/// origin.
pub async fn ensure_link_in(repo: &Repository, linked: Option<&ForgeRepo>) -> Result<()> {
    let remote = shoal_core::git::origin_url(&repo.path)
        .await?
        .context("forge lookup needs an origin remote")?;
    ensure!(
        linked.is_some_and(|linked| linked.is_remote(&remote)),
        "link belongs to a different repository"
    );
    Ok(())
}

/// The one of `workspaces` in `repo` that already has the branch `name`
/// selects, as typed or as a remote's, which a start on it goes into.
async fn owning_workspace(
    workspaces: &[Workspace],
    repo: &Repository,
    name: &str,
) -> Result<Option<Workspace>> {
    let remote = git::remote_branch(&repo.path, name).await?;
    let workspaces = launches::workspace::repository_workspaces(workspaces, repo);
    Ok(launches::on_branch(&workspaces, name, remote.as_ref()).cloned())
}
