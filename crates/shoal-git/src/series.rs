use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context as _, Result};
use shoal_refs::CommitId;

/// A commit of a series: its ID, its parent, its subject and its patch ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesCommit {
    pub commit: CommitId,
    pub parent: CommitId,
    pub subject: String,
    /// The ID of the changes it makes, whatever its base and commit ID,
    /// whitespace and binary content included; empty for a commit that
    /// changes nothing.
    pub patch_id: String,
}

/// The commits of `base..head` in `repo`, oldest first; none when the
/// series holds a merge, whose changes no patch ID states.
pub async fn commits(
    repo: &Path,
    base: &CommitId,
    head: &CommitId,
) -> Result<Option<Vec<SeriesCommit>>> {
    let range = format!("{base}..{head}");
    let merges = crate::run(repo, &["rev-list", "--merges", "--count", &range]).await?;
    if merges.trim() != "0" {
        return Ok(None);
    }
    let listed = crate::run_isolated(
        repo,
        &[
            "log",
            "--reverse",
            "--no-color",
            "--format=%H %P %s",
            &range,
        ],
    )
    .await?;
    let patch_ids = patch_ids_by_commit(repo, &range).await?;
    let commits = (listed.lines())
        .map(|line| listed_commit(line, &patch_ids))
        .collect::<Result<_>>()?;
    Ok(Some(commits))
}

/// The patch ID of each commit of `base..head` in `repo`, oldest first;
/// none when the series holds a merge. Two series whose IDs are equal make
/// the same changes, commit by commit, whatever their bases and commit IDs.
pub async fn patch_ids(
    repo: &Path,
    base: &CommitId,
    head: &CommitId,
) -> Result<Option<Vec<String>>> {
    let commits = commits(repo, base, head).await?;
    Ok(commits.map(|commits| commits.into_iter().map(|commit| commit.patch_id).collect()))
}

/// The commit `line` of `git log --format='%H %P %s'` lists, with its patch
/// ID among `patch_ids`.
fn listed_commit(line: &str, patch_ids: &HashMap<String, String>) -> Result<SeriesCommit> {
    let mut parts = line.splitn(3, ' ');
    let commit = parts.next().unwrap_or_default();
    let parent = (parts.next())
        .filter(|parent| !parent.is_empty())
        .with_context(|| format!("commit {commit} of the series has no parent"))?;
    Ok(SeriesCommit {
        commit: commit.into(),
        parent: parent.into(),
        subject: parts.next().unwrap_or_default().to_owned(),
        patch_id: patch_ids.get(commit).cloned().unwrap_or_default(),
    })
}

/// The patch ID of each commit of `range` in `repo` that changes
/// something, by its commit ID.
async fn patch_ids_by_commit(repo: &Path, range: &str) -> Result<HashMap<String, String>> {
    let mut log = crate::isolated_command(repo);
    log.args([
        "log",
        "--no-color",
        "--no-ext-diff",
        "--binary",
        "--patch",
        "--format=commit %H",
        range,
    ]);
    let patches = crate::bounded(log).output().await?;
    let mut patch_id = crate::isolated_command(repo);
    patch_id.args(["patch-id", "--verbatim"]);
    let ids = crate::bounded(patch_id).input(patches).output().await?;
    Ok((ids.lines())
        .filter_map(|line| line.split_once(' '))
        .map(|(id, commit)| (commit.to_owned(), id.to_owned()))
        .collect())
}

#[cfg(test)]
mod tests;
