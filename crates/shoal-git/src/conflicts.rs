use std::path::Path;

use anyhow::{Context, Result};
use shoal_refs::CommitId;

use crate::{commit_answers::CommitAnswers, merge_tree::trial};

mod copies;

/// The paths that conflict when `head` merges into `target`. Remembered,
/// since each poll of a linked PR asks.
pub async fn merge_conflicts(
    repo: &Path,
    head: &CommitId,
    target: &CommitId,
) -> Result<Vec<String>> {
    static CONFLICTS: CommitAnswers<Vec<String>> = CommitAnswers::new();
    let ask = async || conflicts_of(repo, head.as_str(), target.as_str()).await;
    CONFLICTS.get(repo, head, target, ask).await
}

async fn conflicts_of(repo: &Path, head: &str, target: &str) -> Result<Vec<String>> {
    let git = trial::driverless(repo).await?;
    let merged = trial::merge(git, target, &[head, target]).await;
    Ok(match merged.context("check merge conflicts")? {
        trial::Merged::Tree(_) => Vec::new(),
        trial::Merged::Conflicts(paths) => paths,
    })
}

/// The paths matching `patterns`, globs relative to the repository root,
/// that both `head` and `target` changed since their merge base, whether or
/// not their changes merge cleanly. A path is left out where `target` took
/// `head`'s own changes to it under new commits, as a rebase merge does.
pub async fn changed_on_both_sides(
    repo: &Path,
    head: &str,
    target: &str,
    patterns: &[String],
) -> Result<Vec<String>> {
    if patterns.is_empty() {
        return Ok(Vec::new());
    }
    let base = crate::diff::merge_base_of(repo, head, target).await?;
    let theirs = changed_paths(repo, base.as_str(), target, patterns).await?;
    let ours = changed_paths(repo, base.as_str(), head, patterns).await?;
    let both = (ours.into_iter()).filter(|path| theirs.contains(path));
    let mut changed = Vec::new();
    for path in both {
        if !carried(repo, base.as_str(), head, target, &path).await? {
            changed.push(path);
        }
    }
    Ok(changed)
}

/// The paths `changed_on_both_sides` lists, or none where `target` already
/// has `head`'s changes, which merging `head` again would not change.
pub async fn changed_on_both_sides_unless_merged(
    repo: &Path,
    head: &str,
    target: &str,
    patterns: &[String],
) -> Result<Vec<String>> {
    let changed = changed_on_both_sides(repo, head, target, patterns).await?;
    if changed.is_empty() || crate::status::merged_into(repo, head, target).await? {
        return Ok(Vec::new());
    }
    Ok(changed)
}

async fn carried(repo: &Path, base: &str, head: &str, target: &str, path: &str) -> Result<bool> {
    let ours = copies::changes(repo, base, head, path).await?;
    let theirs = copies::changes(repo, base, target, path).await?;
    Ok(copies::carried(&ours, &theirs))
}

/// The paths that differ between two commits, and those of them the later
/// commit deleted, which a directory rename moves away.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ChangedPaths {
    pub paths: Vec<String>,
    pub deleted: Vec<String>,
}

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
    let output = crate::run_isolated(repo, &args).await?;
    Ok(changed_paths_of(&output))
}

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

async fn changed_paths(
    repo: &Path,
    from: &str,
    to: &str,
    patterns: &[String],
) -> Result<Vec<String>> {
    let mut args = vec!["diff", "--name-only", "--no-renames", "-z", from, to, "--"];
    let pathspecs: Vec<String> = patterns.iter().map(|p| format!(":(top,glob){p}")).collect();
    args.extend(pathspecs.iter().map(String::as_str));
    let output = crate::run_isolated(repo, &args).await?;
    Ok(output
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
}

#[cfg(test)]
mod tests;
