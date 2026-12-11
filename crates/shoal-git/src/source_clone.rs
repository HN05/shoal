//! The clone of a content source's repository that the daemon keeps in its
//! state directory and reads in place: one branch, checked out, that follows
//! the remote.
use std::path::Path;

use anyhow::{Context, Result, bail};
use shoal_refs::{BranchName, CommitId};
use tokio::process::Command;

use super::{PROGRAM, config_value, isolated_command, resolve_commit, run_isolated};

/// The keys in the clone's config that record what it was cloned for, which
/// `git remote get-url` cannot tell once `insteadOf` rewrites the URL.
const URL_KEY: &str = "shoal.sourceUrl";
const BRANCH_KEY: &str = "shoal.sourceBranch";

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

pub async fn is_clone_of(repo: &Path, url: &str, branch: Option<&BranchName>) -> Result<bool> {
    let cloned_url = config_value(repo, URL_KEY).await?;
    let cloned_branch = config_value(repo, BRANCH_KEY).await?;
    Ok(cloned_url.as_deref() == Some(url)
        && cloned_branch.as_deref() == branch.map(BranchName::as_str))
}

pub async fn fetch(repo: &Path) -> Result<Option<CommitId>> {
    run_isolated(repo, &[super::FETCH_SAFE_ARGS, &["--prune"]].concat()).await?;
    let head = resolve_commit(repo, "HEAD", run_isolated).await?;
    let fetched = resolve_commit(repo, UPSTREAM, run_isolated).await?;
    Ok((fetched != head).then_some(fetched))
}

pub async fn check_out(repo: &Path, commit: &CommitId) -> Result<()> {
    run_isolated(repo, &["reset", "--quiet", "--hard", commit.as_str()]).await?;
    run_isolated(repo, &["clean", "--quiet", "-ffdx"]).await?;
    Ok(())
}

/// The branch of the remote that the clone at `repo` follows, which an
/// edit pushes to.
pub async fn followed_branch(repo: &Path) -> Result<BranchName> {
    let upstream = run_isolated(repo, &["rev-parse", "--abbrev-ref", UPSTREAM]).await?;
    let branch = (upstream.trim().strip_prefix("origin/"))
        .with_context(|| format!("the clone follows {upstream:?}, not a branch of origin"))?;
    Ok(BranchName::from(branch))
}

/// The commit the clone at `repo` has checked out.
pub async fn head(repo: &Path) -> Result<CommitId> {
    resolve_commit(repo, "HEAD", run_isolated).await
}

/// Check out `commit` of the clone at `repo` at `worktree`, a new worktree
/// on no branch, where an edit is made and pushed while the clone itself
/// stays as the remote has it.
pub async fn add_edit_worktree(repo: &Path, worktree: &Path, commit: &CommitId) -> Result<()> {
    super::detached::remove(worktree).await?;
    run_isolated(repo, &["worktree", "prune"]).await?;
    let path = worktree
        .to_str()
        .context("the edit worktree's path is no UTF-8")?;
    run_isolated(
        repo,
        &[
            "worktree",
            "add",
            "--quiet",
            "--detach",
            "--",
            path,
            commit.as_str(),
        ],
    )
    .await
    .map(drop)
}

/// Commit everything that changed under `path`, relative to `worktree`,
/// ignored files included, with `message`, with the user's identity;
/// whether there was anything to commit.
pub async fn commit_path(worktree: &Path, path: &str, message: &str) -> Result<bool> {
    // Forced: an ignore rule of the source must not drop a file of the edit.
    run_isolated(worktree, &["add", "--all", "--force", "--", path]).await?;
    let staged = run_isolated(worktree, &["diff", "--cached", "--name-only"]).await?;
    if staged.trim().is_empty() {
        return Ok(false);
    }
    run_isolated(worktree, &["commit", "--quiet", "--message", message]).await?;
    Ok(true)
}

/// How a push of an edit ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Pushed {
    Done(CommitId),
    /// The remote's branch moved on, so the push would have dropped commits.
    Rejected,
}

/// Push the commit checked out at `worktree` to `branch` of `origin`.
pub async fn push(worktree: &Path, branch: &BranchName) -> Result<Pushed> {
    let head = resolve_commit(worktree, "HEAD", run_isolated).await?;
    let refspec = format!("HEAD:{}", super::local_ref(branch));
    let mut command = isolated_command(worktree);
    command.args([
        "push",
        "--porcelain",
        "--no-verify",
        "--",
        "origin",
        &refspec,
    ]);
    let output = super::bounded(command).capture().await?;
    if output.status.success() {
        return Ok(Pushed::Done(head));
    }
    if rejected(&String::from_utf8_lossy(&output.stdout)) {
        return Ok(Pushed::Rejected);
    }
    bail!(
        "git push to {branch}: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    )
}

/// Whether `git push --porcelain` printed that the remote refused a ref
/// because it moved on.
fn rejected(porcelain: &str) -> bool {
    (porcelain.lines()).any(|line| line.starts_with('!') && line.contains("[rejected]"))
}

/// Fetch `branch` from `origin` into the worktree's clone; the commit it
/// names now. A planning request or the background fetch can move the
/// shared `origin/<branch>` ref at any time, so the caller reads this
/// commit, not the ref, from here on.
pub async fn fetch_followed(worktree: &Path, branch: &BranchName) -> Result<CommitId> {
    run_isolated(worktree, &[super::FETCH_SAFE_ARGS, &["origin"]].concat()).await?;
    resolve_commit(worktree, &format!("origin/{branch}"), run_isolated).await
}

/// Replay the edit at `worktree` onto `onto`, unless `onto` changed `path`
/// since `base`, the commit the edit was checked against: a change there
/// needs the edit planned and approved again.
pub async fn rebase_unless_changed(
    worktree: &Path,
    onto: &CommitId,
    base: &CommitId,
    path: &str,
) -> Result<()> {
    let mut diff = isolated_command(worktree);
    diff.args(["diff", "--quiet", base.as_str(), onto.as_str(), "--", path]);
    // `git diff --quiet` exits 1 when the path changed.
    if super::output_unless(diff, 1).await?.is_none() {
        bail!("{path} changed on the remote since this change was planned; run the command again");
    }
    if let Err(error) = run_isolated(worktree, &["rebase", "--quiet", onto.as_str()]).await {
        // Leave no rebase in progress for the worktree's removal to trip on.
        let _ = run_isolated(worktree, &["rebase", "--abort"]).await;
        return Err(error.context(format!("rebase the edit onto {onto}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests;
