use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context as _, Result};
use shoal_refs::CommitId;

use crate::commit_answers::CommitAnswers;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeriesCommit {
    pub commit: CommitId,
    pub parent: CommitId,
    pub subject: String,
    pub patch_id: String,
}

/// The commits of `base..head` in `repo`, oldest first; none when the
/// series holds a merge, whose changes no patch ID states. Remembered, since
/// each poll of a head's review status asks and the patches take seconds.
pub async fn commits(
    repo: &Path,
    base: &CommitId,
    head: &CommitId,
) -> Result<Option<Vec<SeriesCommit>>> {
    static SERIES: CommitAnswers<Option<Vec<SeriesCommit>>> = CommitAnswers::new();
    (SERIES.get(repo, base, head, async || {
        read_commits(repo, base, head).await
    }))
    .await
}

async fn read_commits(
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
    let patch_ids = patch_ids_by_commit(repo, &range, head).await?;
    let commits = (listed.lines())
        .map(|line| listed_commit(line, &patch_ids))
        .collect::<Result<_>>()?;
    Ok(Some(commits))
}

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

async fn patch_ids_by_commit(
    repo: &Path,
    range: &str,
    head: &CommitId,
) -> Result<HashMap<String, String>> {
    let mut log = crate::isolated_command(repo);
    log.arg(format!("--attr-source={head}"));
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
