//! The branches whose CI runs a scoped caller acts on.
use anyhow::{Context, Result, ensure};
use shoal_daemon_base::callers::reach::Need;
use shoal_daemon_base::callers::{Caller, Requester};
use shoal_git::{self as git, default_branch::DefaultBranchLookup};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{hub::directory::Directory, model::Repository};

use super::place::RunPlace;
use crate::{Links, daemon::Daemon};

impl Links {
    /// Refuse `caller` a run on `branch` in the repository of `place`,
    /// unless it is the repository's default branch or the branch of a
    /// workspace there that the caller's scope reaches; a run without a
    /// branch, as on a tag, is the user's.
    pub(super) async fn ensure_run_branch_in_reach(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        place: &RunPlace,
        branch: Option<&str>,
    ) -> Result<()> {
        if caller.acts_on_any_run() {
            return Ok(());
        }
        let branch = branch.context("scoped processes act only on CI runs of a branch")?;
        let repository = place.repository_id().context(
            "scoped processes act only on CI runs of the repository of a space their scope reaches",
        )?;
        ensure!(
            branch_in_reach(daemon, caller, repository, branch).await?,
            "{branch} is neither the default branch nor the branch of a workspace in this space's scope"
        );
        Ok(())
    }
}

/// Whether `branch` of `repository` is its default branch or the branch of
/// a workspace there, on any machine, that `caller` controls, a space an
/// approval of its command let it control among them.
pub async fn branch_in_reach(
    daemon: &dyn Daemon,
    caller: &Caller,
    repository: &RepositoryId,
    branch: &str,
) -> Result<bool> {
    if local_branch_in_reach(daemon, caller, repository, branch).await? {
        return Ok(true);
    }
    let checkout = daemon.repositories().repository(repository).await?;
    if is_default_branch(&checkout, branch).await? {
        return Ok(true);
    }
    branch_elsewhere_in_reach(daemon, caller, &checkout, branch).await
}

async fn is_default_branch(checkout: &Repository, branch: &str) -> Result<bool> {
    let default = git::default_branch::resolve(&checkout.path, DefaultBranchLookup::Cached);
    Ok(default.await?.as_str() == branch)
}

/// Whether `branch` is the branch of a workspace of `repository` on this
/// machine that `caller` controls.
async fn local_branch_in_reach(
    daemon: &dyn Daemon,
    caller: &Caller,
    repository: &RepositoryId,
    branch: &str,
) -> Result<bool> {
    let reach = daemon.scope().reach(caller, Need::Control).await?;
    let mut workspaces = Vec::new();
    match reach.roots() {
        None => workspaces = daemon.spaces().workspaces_within(None).await?,
        Some(roots) => {
            for root in roots {
                workspaces.extend(daemon.spaces().workspaces_within(Some(root)).await?);
            }
        }
    }
    Ok(workspaces.iter().any(|workspace| {
        workspace.repository_id() == repository
            && workspace.branch().is_some_and(|own| own.as_str() == branch)
    }))
}

/// Whether `branch` is the branch of a workspace on another machine, in a
/// repository of the same origin as `checkout`, that `caller` controls.
async fn branch_elsewhere_in_reach(
    daemon: &dyn Daemon,
    caller: &Caller,
    checkout: &Repository,
    branch: &str,
) -> Result<bool> {
    let directory = daemon.hub().other_machines().await.with_context(|| {
        format!(
            "{branch} is neither the default branch nor the branch of a workspace in this \
                 space's scope on this machine, and the other machines' workspaces could not \
                 be checked; retry once the hub can be reached"
        )
    })?;
    let Some(directory) = directory else {
        return Ok(false);
    };
    let Some(origin) = git::origins().identity_in_time(&checkout.source).await else {
        return Ok(false);
    };
    for id in workspaces_on_branch(&directory, &origin, branch) {
        if daemon.scope().controls(caller, id).await? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The spaces `directory` lists as workspaces on `branch` of a repository
/// whose origin's key is `origin`.
fn workspaces_on_branch<'a>(
    directory: &'a Directory,
    origin: &'a str,
    branch: &'a str,
) -> impl Iterator<Item = &'a SpaceId> {
    (directory.spaces.iter())
        .map(|listed| &listed.space)
        .filter(move |space| {
            let repository = space.repository.as_ref();
            repository.and_then(|repository| repository.origin.as_deref()) == Some(origin)
        })
        .filter(move |space| {
            let own = space
                .worktree
                .as_ref()
                .and_then(|worktree| worktree.branch.as_ref());
            own.is_some_and(|own| own.as_str() == branch)
        })
        .map(|space| &space.id)
}

#[cfg(test)]
mod tests;
