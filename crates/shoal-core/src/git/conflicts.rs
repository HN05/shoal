//! Merge conflict detection without touching the worktree.
use std::path::Path;

use anyhow::{Context, Result};

use crate::{git, git::merge_tree::Merge};

/// The paths a merge of `head` and `target` leaves conflicted; empty when it
/// is clean.
pub async fn merge_conflicts(repo: &Path, head: &str, target: &str) -> Result<Vec<String>> {
    let args = ["--name-only", "--no-messages", "-z", head, target];
    let stdout = match git::merge_tree::write_tree(repo, &args)
        .await
        .context("check merge conflicts")?
    {
        Merge::Clean(_) => return Ok(Vec::new()),
        Merge::Conflicted(stdout) => stdout,
    };
    let stdout = String::from_utf8(stdout).context("Git paths are not UTF-8")?;
    Ok(conflicted_paths(&stdout))
}

/// The paths matching `patterns`, globs relative to the repository root,
/// that both `head` and `target` changed since their merge base, whether or
/// not their changes merge cleanly.
pub async fn changed_on_both_sides(
    repo: &Path,
    head: &str,
    target: &str,
    patterns: &[String],
) -> Result<Vec<String>> {
    if patterns.is_empty() {
        return Ok(Vec::new());
    }
    let base = git::diff::merge_base_of(repo, head, target).await?;
    let theirs = changed_paths(repo, base.as_str(), target, patterns).await?;
    let ours = changed_paths(repo, base.as_str(), head, patterns).await?;
    Ok(ours
        .into_iter()
        .filter(|path| theirs.contains(path))
        .collect())
}

/// The paths that differ between two commits, and those of them the later
/// commit deleted, which a directory rename moves away.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ChangedPaths {
    pub paths: Vec<String>,
    pub deleted: Vec<String>,
}

/// The paths that differ between the commits `from` and `to`.
pub async fn changed_between(repo: &Path, from: &str, to: &str) -> Result<ChangedPaths> {
    // Whatever the repository's config hides, a submodule's update can conflict.
    let args = [
        "diff",
        "--name-status",
        "--no-renames",
        "--ignore-submodules=none",
        "-z",
        from,
        to,
        "--",
    ];
    let output = git::run_isolated(repo, &args).await?;
    Ok(changed_paths_of(&output))
}

/// The paths of `--name-status -z` output, each after its status.
fn changed_paths_of(output: &str) -> ChangedPaths {
    let mut changed = ChangedPaths::default();
    let mut fields = output.split('\0').filter(|field| !field.is_empty());
    while let (Some(status), Some(path)) = (fields.next(), fields.next()) {
        if status == "D" {
            changed.deleted.push(path.to_owned());
        }
        changed.paths.push(path.to_owned());
    }
    changed
}

/// Every path when `patterns` is empty.
async fn changed_paths(
    repo: &Path,
    from: &str,
    to: &str,
    patterns: &[String],
) -> Result<Vec<String>> {
    let mut args = vec!["diff", "--name-only", "--no-renames", "-z", from, to, "--"];
    let pathspecs: Vec<String> = patterns.iter().map(|p| format!(":(top,glob){p}")).collect();
    args.extend(pathspecs.iter().map(String::as_str));
    let output = git::run_isolated(repo, &args).await?;
    Ok(output
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
}

/// The paths after the tree ID in `-z` output.
fn conflicted_paths(stdout: &str) -> Vec<String> {
    stdout
        .split('\0')
        .skip(1)
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests;
