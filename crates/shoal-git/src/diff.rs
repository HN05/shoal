use std::path::Path;

use anyhow::Result;
use shoal_protocol::diffs::DiffDisplay;
use shoal_refs::CommitId;
use tokio::process::Command;

use super::run;

pub async fn between_directories(root: &Path, old: &str, new: &str) -> Result<String> {
    let mut command = Command::new(super::PROGRAM);
    crate::env::hand_down(command.as_std_mut());
    command
        .current_dir(root)
        .args(["diff", "--no-index", "--no-color", "--no-ext-diff"])
        .args(["--src-prefix=", "--dst-prefix=", "--"])
        .args([old, new]);
    let output = super::bounded(command).capture().await?;
    // Exit status 1 means the directories differ.
    match output.status.code() {
        Some(0 | 1) => Ok(String::from_utf8_lossy(&output.stdout).into_owned()),
        _ => anyhow::bail!(
            "git diff {old} {new}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ),
    }
}

/// The newest commit of `reference` that HEAD builds on. Git reads the
/// fork point from the reflog of `reference`, so it survives a rewrite of
/// `reference` but misses newer commits the reflog lacks, where the merge
/// base is newer.
pub async fn branch_start(repo: &Path, reference: &str) -> Result<CommitId> {
    let fork_point = fork_point(repo, reference).await.ok();
    let merge_base = merge_base(repo, reference).await;
    match (fork_point, merge_base) {
        (Some(fork_point), Ok(merge_base)) => {
            let (older, newer) = (fork_point.as_str(), merge_base.as_str());
            let stale = crate::is_ancestor(repo, older, newer, crate::command).await?;
            Ok(if stale { merge_base } else { fork_point })
        }
        (Some(fork_point), Err(_)) => Ok(fork_point),
        (None, merge_base) => merge_base,
    }
}

/// `start`, or `merged`, a merged base's HEAD, while HEAD still holds that
/// work and `start` is older: a squash or rebase merge left it outside the
/// branch `start` comes from until HEAD rebases past it.
pub async fn past_merged(repo: &Path, start: CommitId, merged: &CommitId) -> Result<CommitId> {
    let head = crate::resolve_commit(repo, "HEAD", crate::run_isolated).await?;
    let holds = crate::contains(repo, &head, merged).await?;
    if holds && crate::contains(repo, merged, &start).await? {
        return Ok(merged.clone());
    }
    Ok(start)
}

async fn fork_point(repo: &Path, rev: &str) -> Result<CommitId> {
    Ok(run(repo, &["merge-base", "--fork-point", rev, "HEAD"])
        .await?
        .trim()
        .into())
}

pub async fn merge_base(repo: &Path, rev: &str) -> Result<CommitId> {
    merge_base_of(repo, "HEAD", rev).await
}

pub async fn merge_base_of(repo: &Path, head: &str, base: &str) -> Result<CommitId> {
    Ok(run(repo, &["merge-base", base, head]).await?.trim().into())
}

pub async fn merge_bases(repo: &Path, one: &str, other: &str) -> Result<Vec<CommitId>> {
    let output = run(repo, &["merge-base", "--all", one, other]).await?;
    Ok(output.lines().map(CommitId::from).collect())
}

pub async fn numstat(repo: &Path, rev: &str) -> Result<String> {
    run(repo, &["diff", "--numstat", rev, "--"]).await
}

/// The patch of the worktree's changes since `rev`, in Git's own format
/// whatever the config prefers.
pub async fn patch(repo: &Path, rev: &str) -> Result<String> {
    let args = ["--no-pager", "diff", "--color=never", "--no-ext-diff"];
    let prefixes = ["--src-prefix=a/", "--dst-prefix=b/"];
    run(repo, &[&args[..], &prefixes[..], &[rev, "--"]].concat()).await
}

/// The patch of the changes from `from` to `to`, in Git's own format
/// whatever the config prefers.
pub async fn patch_between(repo: &Path, from: &CommitId, to: &CommitId) -> Result<String> {
    let args = ["--no-pager", "diff", "--color=never", "--no-ext-diff"];
    let prefixes = ["--src-prefix=a/", "--dst-prefix=b/"];
    let commits = [from.as_str(), to.as_str(), "--"];
    run(repo, &[&args[..], &prefixes[..], &commits[..]].concat()).await
}

pub fn shown_elsewhere(repo: &Path, rev: &str, display: DiffDisplay) -> Command {
    let mut command = super::command(repo);
    let color = match display.color {
        true => "--color=always",
        false => "--color=never",
    };
    command.args(["--no-pager", "diff", color]);
    if display.patch {
        // A parser reads Git's own patch, whatever the config prefers.
        command.args(["--no-ext-diff", "--src-prefix=a/", "--dst-prefix=b/"]);
    }
    command.args([rev, "--"]);
    if let Some(columns) = display.columns {
        command.env("COLUMNS", columns.to_string());
    }
    command
}

#[cfg(test)]
mod tests;
