//! No method changes a branch or a checkout, so one that does not apply
//! cleanly leaves everything as it was.
use std::path::Path;

use anyhow::{Context, Result};
use shoal_refs::CommitId;
use tokio::process::Command;

use crate::{
    merge_tree::{self, Merged},
    run_isolated as git_run, scratch,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Applied {
    Commit(CommitId),
    Unchanged,
    Conflicts(String),
}

pub(crate) async fn merge(
    repo: &Path,
    previous: &CommitId,
    source: &CommitId,
    message: &str,
) -> Result<Applied> {
    if is_ancestor(repo, source, previous).await? {
        return Ok(Applied::Unchanged);
    }
    if is_ancestor(repo, previous, source).await? {
        return Ok(Applied::Commit(source.clone()));
    }
    let tree = match merge_tree::merge(repo, previous.as_str(), source.as_str()).await? {
        Merged::Tree(tree) => tree,
        Merged::Conflicts(report) => return Ok(Applied::Conflicts(report)),
    };
    let message = cleaned_message(crate::isolated_command(repo), message).await?;
    let commit = commit_tree(repo, &tree, &[previous, source], message).await;
    Ok(Applied::Commit(commit.context("make the merge commit")?))
}

async fn is_ancestor(repo: &Path, first: &CommitId, second: &CommitId) -> Result<bool> {
    crate::is_ancestor(
        repo,
        first.as_str(),
        second.as_str(),
        crate::isolated_command,
    )
    .await
}

pub(crate) async fn squash(
    repo: &Path,
    previous: &CommitId,
    source: &CommitId,
    message: Option<&str>,
) -> Result<Applied> {
    let tree = match merge_tree::merge(repo, previous.as_str(), source.as_str()).await? {
        Merged::Tree(tree) => tree,
        Merged::Conflicts(report) => return Ok(Applied::Conflicts(report)),
    };
    if tree == merge_tree::tree_of(repo, previous.as_str()).await? {
        return Ok(Applied::Unchanged);
    }
    let message = match message {
        Some(message) => message.to_owned(),
        None => squash_message(repo, previous, source).await?,
    };
    let message = cleaned_message(crate::isolated_command(repo), &message).await?;
    let commit = commit_tree(repo, &tree, &[previous], message).await;
    Ok(Applied::Commit(
        commit.context("make the squash merge's commit")?,
    ))
}

async fn commit_tree(
    repo: &Path,
    tree: &str,
    parents: &[&CommitId],
    message: String,
) -> Result<CommitId> {
    let mut command = crate::isolated_command(repo);
    command.args(["commit-tree", tree]);
    for parent in parents {
        command.args(["-p", parent.as_str()]);
    }
    command.args(["-F", "-"]);
    let commit = crate::bounded(command).input(message).output().await?;
    Ok(commit.trim().into())
}

async fn squash_message(repo: &Path, previous: &CommitId, source: &CommitId) -> Result<String> {
    let range = format!("{previous}..{source}");
    let count = git_run(repo, &["rev-list", "--count", &range, "--"]).await?;
    if count.trim() == "1" {
        return git_run(repo, &["show", "-s", "--format=%B", source.as_str(), "--"]).await;
    }
    let log = git_run(
        repo,
        &[
            "log",
            "--no-decorate",
            "--no-color",
            "--no-mailmap",
            "--no-show-signature",
            "--date=default",
            "--format=medium",
            &range,
            "--",
        ],
    )
    .await?;
    Ok(format!("Squashed commit of the following:\n\n{log}"))
}

pub(crate) async fn cleaned_message(mut git: Command, message: &str) -> Result<String> {
    git.arg("stripspace");
    crate::bounded(git)
        .input(message)
        .output()
        .await
        .context("clean the squash merge's message")
}

pub(crate) async fn rebase(repo: &Path, previous: &CommitId, source: &CommitId) -> Result<Applied> {
    let worktree = scratch::MERGE.add(repo, source).await?;
    let rebased = rebase_in(&worktree, previous).await;
    scratch::MERGE.remove(repo).await?;
    rebased
}

async fn rebase_in(worktree: &Path, previous: &CommitId) -> Result<Applied> {
    let output = crate::bounded(rebase_command(worktree, previous.as_str()))
        .capture()
        .await
        .context("rebase the branch")?;
    if !output.status.success() {
        return Ok(Applied::Conflicts(format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout).trim_end(),
            String::from_utf8_lossy(&output.stderr).trim_end()
        )));
    }
    let commit = crate::resolve_commit(worktree, "HEAD", git_run).await?;
    Ok(match commit == *previous {
        true => Applied::Unchanged,
        false => Applied::Commit(commit),
    })
}

/// `git rebase` of `worktree`'s HEAD onto `onto`, flattening merges and
/// leaving out changes `onto` has, without hooks or the user's settings
/// that would change what it copies.
fn rebase_command(worktree: &Path, onto: &str) -> tokio::process::Command {
    let mut command = crate::isolated_command_without_submodules(worktree);
    command.args([
        "-c",
        "rebase.rebaseMerges=false",
        "rebase",
        "--no-autosquash",
        "--no-autostash",
        "--no-update-refs",
        onto,
    ]);
    // Nothing may wait on an editor.
    command.env("GIT_EDITOR", "true");
    command
}

/// The wrapper runs this only after stopping the merge process group: a
/// rebase it interrupted ran in a worktree of its own, which goes.
pub(crate) async fn remove_rebase(repo: &Path) -> Result<()> {
    scratch::MERGE
        .remove(repo)
        .await
        .context("could not remove the interrupted merge's rebase worktree")
}

#[cfg(test)]
mod tests;
