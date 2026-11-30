//! A local branch that pushes to a fork PR's head branch, through a remote
//! of its own for the fork.
use std::path::Path;

use anyhow::{Result, ensure};
use shoal_refs::{BranchName, CommitId};

use crate::git;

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
    if let Some(configured) = git::configured_remote_url(repo, remote).await? {
        ensure!(
            configured == *url,
            "the remote {remote} fetches from {configured}, not from the fork at {url}; remove it with git remote remove {remote}, then retry"
        );
    }
    let fork_ref = git::local_ref(fork_branch);
    let tracking = format!("refs/remotes/{remote}/{fork_branch}");
    let settings = [
        (format!("remote.{remote}.url"), url.clone()),
        (
            format!("remote.{remote}.fetch"),
            format!("+{fork_ref}:{tracking}"),
        ),
        (
            format!("remote.{remote}.push"),
            format!("{}:{fork_ref}", git::local_ref(branch)),
        ),
        (format!("remote.{remote}.tagOpt"), "--no-tags".to_owned()),
        (format!("branch.{branch}.remote"), remote.clone()),
        (format!("branch.{branch}.merge"), fork_ref.clone()),
        (format!("branch.{branch}.pushRemote"), remote.clone()),
    ];
    for (key, value) in &settings {
        git::run_isolated(repo, &["config", "--replace-all", key, value]).await?;
    }
    git::run_isolated(repo, &["update-ref", &tracking, commit.as_str()]).await?;
    Ok(())
}

/// The ref that tracks the fork's head for `branch`, which pushes there.
pub async fn tracking_ref(repo: &Path, branch: &BranchName) -> Result<String> {
    let upstream = git::upstream(repo, &git::local_ref(branch)).await?;
    let tracking = upstream
        .map(|upstream| upstream.tracking)
        .unwrap_or_default();
    ensure!(
        !tracking.is_empty(),
        "branch {branch} tracks no fork head; shoal branch create --head sets it up"
    );
    Ok(tracking)
}

/// Record `commit`, which the forge reports as the fork's head and which is
/// fetched, as what the fork has where `branch` pushes.
pub async fn record_head(repo: &Path, branch: &BranchName, commit: &CommitId) -> Result<()> {
    let tracking = tracking_ref(repo, branch).await?;
    git::run_isolated(repo, &["update-ref", &tracking, commit.as_str()]).await?;
    Ok(())
}

/// What a failed push of a branch that pushes to PR `pull`'s head in a fork
/// adds to Git's own reason, which the forge's refusal gives.
pub fn refused_push_hint(pull: crate::forge::numbers::PullNumber) -> String {
    format!(
        "if the fork no longer lets maintainers push to PR #{pull}'s head, shoal branch create <name> gives the workspace a branch of its own, for a new PR"
    )
}

#[cfg(test)]
mod tests;
