//! The branches whose CI runs a scoped caller acts on.
use anyhow::{Context, Result, ensure};
use shoal_daemon_base::callers::reach::Need;
use shoal_daemon_base::callers::{Caller, Requester};
use shoal_git::{self as git, default_branch::DefaultBranchLookup};
use shoal_ids::repository_ids::RepositoryId;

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
/// a workspace there that `caller` controls, a space an approval of its
/// command let it control among them.
pub async fn branch_in_reach(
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
    let reached = workspaces.iter().any(|workspace| {
        workspace.repository_id() == repository
            && workspace.branch().is_some_and(|own| own.as_str() == branch)
    });
    if reached {
        return Ok(true);
    }
    let checkout = daemon.repositories().repository(repository).await?;
    let default = git::default_branch::resolve(&checkout.path, DefaultBranchLookup::Cached);
    Ok(default.await?.as_str() == branch)
}
