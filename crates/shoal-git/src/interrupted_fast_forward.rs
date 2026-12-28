//! Git writes a fast-forward's files and index before its branch. When the
//! branch write fails, as on a full disk or a held lock, the checkout shows
//! the whole update as staged changes.
use std::path::Path;

use anyhow::Result;
use shoal_refs::{BranchName, CommitId};

use crate::{
    merge::{checkout_changes, unfinished_operation},
    run_isolated as git_run,
    temporary_index::TemporaryIndex,
};

/// Moves `branch` to the commit that its checkout already holds, and returns
/// that commit. Does nothing unless the files and index equal a commit
/// between the branch and `upstream`, so nothing staged can be unpublished
/// work, and `ORIG_HEAD` shows that no reset left them there. The reflog
/// cannot name the commit, since Git may stop before writing it.
pub async fn finish(
    checkout: &Path,
    branch: &BranchName,
    upstream: &CommitId,
) -> Result<Option<CommitId>> {
    if crate::head_branch(checkout).await?.as_ref() != Some(branch)
        || !only_staged(&checkout_changes(checkout).await?)
        || unfinished_operation(checkout).await?.is_some()
    {
        return Ok(None);
    }
    let reference = crate::local_ref(branch);
    let previous = crate::resolve_commit(checkout, &reference, git_run).await?;
    if !merge_started_at(checkout, &previous).await? {
        return Ok(None);
    }
    let index = TemporaryIndex::copy_of(checkout).await?;
    let staged = index.run(&["write-tree"]).await?;
    let Some(target) = commit_with_tree(checkout, &previous, upstream, staged.trim()).await? else {
        return Ok(None);
    };
    git_run(
        checkout,
        &[
            "update-ref",
            "-m",
            "shoal: finish interrupted fast-forward",
            &reference,
            target.as_str(),
            previous.as_str(),
        ],
    )
    .await?;
    Ok(Some(target))
}

/// Git points `ORIG_HEAD` at the branch before a merge moves it, and at the
/// commit left behind when a reset does.
async fn merge_started_at(checkout: &Path, commit: &CommitId) -> Result<bool> {
    const ORIG_HEAD: &str = "ORIG_HEAD";
    Ok(crate::ref_exists(checkout, ORIG_HEAD).await?
        && crate::resolve_commit(checkout, ORIG_HEAD, git_run).await? == *commit)
}

fn only_staged(status: &str) -> bool {
    !status.is_empty()
        && status
            .lines()
            .all(|line| !line.starts_with(' ') && line.as_bytes().get(1) == Some(&b' '))
}

async fn commit_with_tree(
    repo: &Path,
    after: &CommitId,
    upstream: &CommitId,
    tree: &str,
) -> Result<Option<CommitId>> {
    let range = format!("{after}..{upstream}");
    let commits = git_run(
        repo,
        &["log", "--ancestry-path", "--format=%H %T", &range, "--"],
    )
    .await?;
    Ok(commits.lines().find_map(|line| {
        let (commit, its_tree) = line.split_once(' ')?;
        (its_tree == tree).then(|| commit.into())
    }))
}

#[cfg(test)]
mod tests;
