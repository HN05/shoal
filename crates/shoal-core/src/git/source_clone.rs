//! The clone of a content source's repository that the daemon keeps in its
//! state directory and reads in place: one branch, checked out, that follows
//! the remote.
use std::path::Path;

use anyhow::Result;
use shoal_refs::{BranchName, CommitId};
use tokio::process::Command;

use super::{PROGRAM, config_value, resolve_commit, run_isolated};

/// The keys in the clone's config that record what it was cloned for, which
/// `git remote get-url` cannot tell once `insteadOf` rewrites the URL.
const URL_KEY: &str = "shoal.sourceUrl";
const BRANCH_KEY: &str = "shoal.sourceBranch";

/// The upstream of the clone's one branch.
const UPSTREAM: &str = "@{upstream}";

/// Clone `branch` of `url`, or its default branch, into `destination`, with
/// the user's Git configuration and credentials but no prompt, since no
/// terminal answers the daemon.
pub async fn clone(url: &str, branch: Option<&BranchName>, destination: &Path) -> Result<()> {
    let mut command = Command::new(PROGRAM);
    crate::env::hand_down(command.as_std_mut());
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .args(["--no-optional-locks", "-c", "core.hooksPath=/dev/null"])
        .args(["clone", "--quiet", "--no-tags", "--single-branch"]);
    if let Some(branch) = branch {
        command.args(["--branch", branch.as_str()]);
    }
    command.arg("--").arg(url).arg(destination);
    // Clones, whose time grows with the repository, have no time limit.
    crate::subprocess::output(command).await?;
    run_isolated(destination, &["config", URL_KEY, url]).await?;
    let branch = branch.map_or("", BranchName::as_str);
    run_isolated(destination, &["config", BRANCH_KEY, branch]).await?;
    Ok(())
}

/// Whether the clone at `repo` was made for `branch` of `url`.
pub async fn is_clone_of(repo: &Path, url: &str, branch: Option<&BranchName>) -> Result<bool> {
    let cloned_url = config_value(repo, URL_KEY).await?;
    let cloned_branch = config_value(repo, BRANCH_KEY).await?;
    Ok(cloned_url.as_deref() == Some(url)
        && cloned_branch.as_deref() == branch.map(BranchName::as_str))
}

/// Fetch the clone's branch; the commit the remote has there now, when it
/// differs from the one checked out.
pub async fn fetch(repo: &Path) -> Result<Option<CommitId>> {
    run_isolated(repo, &[super::FETCH_SAFE_ARGS, &["--prune"]].concat()).await?;
    let head = resolve_commit(repo, "HEAD", run_isolated).await?;
    let fetched = resolve_commit(repo, UPSTREAM, run_isolated).await?;
    Ok((fetched != head).then_some(fetched))
}

/// Check out `commit`, which [`fetch`] returned, discarding anything else in
/// the clone's files.
pub async fn check_out(repo: &Path, commit: &CommitId) -> Result<()> {
    run_isolated(repo, &["reset", "--quiet", "--hard", commit.as_str()]).await?;
    run_isolated(repo, &["clean", "--quiet", "-ffdx"]).await?;
    Ok(())
}

#[cfg(test)]
mod tests;
