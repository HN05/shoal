//! Refs that keep the trees a copy's records name from Git's pruning.
use std::path::Path;

use anyhow::{Context as _, Result};
use shoal_refs::CommitId;

use crate::{run_isolated, temporary_index::TemporaryIndex};

/// A ref with the time of its commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRef {
    pub reference: String,
    pub commit: CommitId,
    /// Seconds since the Unix epoch.
    pub committed: i64,
}

/// Points `reference` at a commit of `tree` whose parent holds `before`,
/// the tree it replaces in a record, so both stay while the record
/// changes.
pub async fn hold(
    worktree: &Path,
    reference: &str,
    tree: &str,
    before: Option<&str>,
) -> Result<()> {
    const MESSAGE: &str = "Files Shoal synced";
    let index = TemporaryIndex::empty(worktree)?;
    let parent = match before.filter(|before| *before != tree) {
        Some(before) => Some(index.run(&["commit-tree", before, "-m", MESSAGE]).await?),
        None => None,
    };
    let mut args = vec!["commit-tree", tree, "-m", MESSAGE];
    if let Some(parent) = &parent {
        args.extend(["-p", parent.trim()]);
    }
    let commit = index.run(&args).await?;
    run_isolated(worktree, &["update-ref", reference, commit.trim()])
        .await
        .map(drop)
}

/// The refs under `prefix`, which ends in `/`.
pub async fn held_refs(repo: &Path, prefix: &str) -> Result<Vec<HeldRef>> {
    let format = "--format=%(objectname) %(committerdate:unix) %(refname)";
    let listed = run_isolated(repo, &["for-each-ref", format, prefix]).await?;
    listed.lines().map(held_ref).collect()
}

fn held_ref(line: &str) -> Result<HeldRef> {
    let mut parts = line.splitn(3, ' ');
    let (Some(commit), Some(committed), Some(reference)) =
        (parts.next(), parts.next(), parts.next())
    else {
        anyhow::bail!("unexpected ref listing: {line}");
    };
    Ok(HeldRef {
        reference: reference.to_owned(),
        commit: CommitId::from(commit),
        committed: (committed.parse())
            .with_context(|| format!("unexpected ref listing: {line}"))?,
    })
}

#[cfg(test)]
mod tests;
