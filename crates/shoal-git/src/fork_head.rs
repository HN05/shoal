//! A local branch that pushes to a fork PR's head branch, through a remote
//! of its own for the fork.
use std::path::Path;

use anyhow::{Result, bail, ensure};
use shoal_refs::{BranchName, CommitId};

use crate::{forge::numbers::PullNumber, model::Workspace};

/// Where a fork PR's head is, and the commit the fork had there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkHead {
    /// The remote that stands for the fork, which fetches only its head.
    pub remote: String,
    /// The fork's URL.
    pub url: String,
    /// The PR's head branch in the fork.
    pub branch: BranchName,
    /// A commit the fork's head branch had, which its tracking ref takes,
    /// so nothing is fetched.
    pub commit: CommitId,
}

/// Configure `head`'s remote and make the local `branch` track its head
/// branch and push there, so plain `git push` updates it. It writes the
/// configuration whether or not `branch` exists yet, so a retry repeats it.
/// A remote of that name that fetches from elsewhere is refused.
pub async fn track_fork_head(repo: &Path, branch: &BranchName, head: &ForkHead) -> Result<()> {
    let ForkHead {
        remote,
        url,
        branch: fork_branch,
        commit,
    } = head;
    ensure_remote_is_the_fork(repo, remote, url).await?;
    let fork_ref = crate::local_ref(fork_branch);
    let tracking = format!("refs/remotes/{remote}/{fork_branch}");
    let settings = [
        (format!("remote.{remote}.url"), url.clone()),
        (
            format!("remote.{remote}.fetch"),
            format!("+{fork_ref}:{tracking}"),
        ),
        (
            format!("remote.{remote}.push"),
            format!("{}:{fork_ref}", crate::local_ref(branch)),
        ),
        (format!("remote.{remote}.tagOpt"), "--no-tags".to_owned()),
        (format!("branch.{branch}.remote"), remote.clone()),
        (format!("branch.{branch}.merge"), fork_ref.clone()),
        (format!("branch.{branch}.pushRemote"), remote.clone()),
    ];
    for (key, value) in &settings {
        crate::run_isolated(repo, &["config", "--replace-all", key, value]).await?;
    }
    crate::run_isolated(
        repo,
        &["update-ref", "--no-deref", &tracking, commit.as_str()],
    )
    .await?;
    Ok(())
}

/// Drop the settings [`track_fork_head`] gave `branch` when a creation of it
/// is cancelled before Git created it, so a later branch of that name
/// pushes as any other. The fork's remote stays, since only that branch
/// pushes through it.
pub async fn forget_uncreated(repo: &Path, branch: &BranchName) -> Result<()> {
    ensure!(
        !crate::ref_exists(repo, &crate::local_ref(branch)).await?,
        "branch {branch} exists, so its settings stay"
    );
    crate::branch::remove_config(repo, branch).await
}

/// Refuse a remote named `remote` that fetches from or pushes to anywhere
/// but the fork at `url`, as Git has it configured, before any rewrite: a
/// branch that pushed through it would update something else.
async fn ensure_remote_is_the_fork(repo: &Path, remote: &str, url: &str) -> Result<()> {
    for key in ["url", "pushurl"] {
        for configured in crate::config_values(repo, &format!("remote.{remote}.{key}")).await? {
            ensure!(
                configured == url,
                "the remote {remote} has the {key} {configured}, not the fork at {url}; remove it with git remote remove {remote}, then retry"
            );
        }
    }
    Ok(())
}

/// The remote that stands for PR `pull`'s fork.
pub fn remote_name(pull: PullNumber) -> String {
    format!("pr-{pull}")
}

/// The fork PR whose head `workspace`'s branch pushes to: the assigned PR
/// it builds on, while the branch pushes through the remote that stands
/// for that PR's fork.
pub async fn pull_pushed_to(workspace: &Workspace) -> Result<Option<PullNumber>> {
    let (Some(pull), Some(branch)) = (workspace.assigned_base_pull(), workspace.branch()) else {
        return Ok(None);
    };
    let target = crate::push_target(&workspace.path, branch).await?;
    Ok((target.remote == remote_name(pull)).then_some(pull))
}

/// The ref that tracks the head of PR `pull`'s fork where `branch` pushes:
/// where the fork's remote's fetch refspec stores that branch. A branch
/// that pushes elsewhere, as an old name does once renamed, or a refspec
/// into another ref is refused, so recording a head never moves another
/// ref.
pub async fn tracking_ref(repo: &Path, branch: &BranchName, pull: PullNumber) -> Result<String> {
    let target = crate::push_target(repo, branch).await?;
    let remote = remote_name(pull);
    ensure!(
        target.remote == remote,
        "branch {branch} pushes to {}, not to PR #{pull}'s fork; shoal branch create --head sets it up",
        target.remote
    );
    let fetched = crate::fetched_into(repo, &remote, &crate::local_ref(&target.branch)).await?;
    let own = format!("refs/remotes/{remote}/");
    match fetched {
        Some(tracking) if tracking.starts_with(&own) => Ok(tracking),
        _ => bail!(
            "remote {remote} fetches {} into no ref of its own; shoal branch create --head sets it up",
            target.branch
        ),
    }
}

/// Record `commit`, which the forge reports as PR `pull`'s head and which
/// is fetched, as what its fork has where `branch` pushes. A symbolic
/// tracking ref is replaced, never followed to the ref it names.
pub async fn record_head(
    repo: &Path,
    branch: &BranchName,
    pull: PullNumber,
    commit: &CommitId,
) -> Result<()> {
    let tracking = tracking_ref(repo, branch, pull).await?;
    crate::run_isolated(
        repo,
        &["update-ref", "--no-deref", &tracking, commit.as_str()],
    )
    .await?;
    Ok(())
}

/// What a failed push of a branch that pushes to PR `pull`'s head in a fork
/// adds to Git's own reason, which the forge's refusal gives.
pub fn refused_push_hint(pull: PullNumber) -> String {
    format!(
        "if the fork no longer lets maintainers push to PR #{pull}'s head, shoal branch create <name> gives the workspace a branch of its own, for a new PR"
    )
}

#[cfg(test)]
mod tests;
