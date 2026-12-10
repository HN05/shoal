use std::path::Path;

use anyhow::Result;
use shoal_protocol::diffs::DiffDisplay;
use shoal_refs::CommitId;
use tokio::process::Command;

use super::run;

/// The diff from the directory `old` to `new`, both relative to `root`,
/// outside any repository; empty when they hold the same files.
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

pub async fn fork_point(repo: &Path, rev: &str) -> Result<CommitId> {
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

/// Every best merge base of two commits: more than one in a criss-cross
/// history, which a merge combines.
pub async fn merge_bases(repo: &Path, one: &str, other: &str) -> Result<Vec<CommitId>> {
    let output = run(repo, &["merge-base", "--all", one, other]).await?;
    Ok(output.lines().map(CommitId::from).collect())
}

pub async fn numstat(repo: &Path, rev: &str) -> Result<String> {
    run(repo, &["diff", "--numstat", rev, "--"]).await
}

/// `git diff` in the worktree at `repo` since `rev`, as a caller on another
/// machine shows it: under the repository's own Git config, without a
/// pager, coloured and as wide as `display` says. Its caller pipes and
/// reads what it writes.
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
