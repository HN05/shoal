use std::path::Path;

use anyhow::{Context, Result, ensure};
use shoal_core::config::repo::{Committed, Merge, WORKTREE_FILES, committed};
use shoal_git::default_branch::{self, DefaultBranch, DefaultBranchLookup};
use shoal_refs::{BranchName, CommitId};

use crate::merge_queue::snapshot::Settings;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueSettings {
    /// The label that queues a PR once the user's login adds it.
    pub label: String,
    /// The branch the queue merges into, whose committed config these are.
    pub default_branch: BranchName,
    pub settings: Settings,
}

/// The queue's settings in the repository config on the remote default
/// branch that `checkout` last fetched, or `None` where the queue is off.
/// No machine's own config layer applies, so every machine reads the same.
/// A merge must not pass the queue because its default branch is unknown,
/// so it looks the branch up once when no fetch recorded it, and fails
/// when that lookup does.
pub async fn committed_settings(checkout: &Path) -> Result<Option<QueueSettings>> {
    let default = default_branch::locate(checkout, DefaultBranchLookup::Discover)
        .await
        .context("could not tell whether the merge queue is on")?;
    settings_at(checkout, &default).await
}

/// The queue's settings as `committed_settings` reads them, or `None` while
/// no fetch has recorded the remote default branch.
pub async fn fetched_settings(checkout: &Path) -> Result<Option<QueueSettings>> {
    let Some(default) = default_branch::fetched(checkout).await? else {
        return Ok(None);
    };
    settings_at(checkout, &default).await
}

async fn settings_at(checkout: &Path, default: &DefaultBranch) -> Result<Option<QueueSettings>> {
    let commit = match &default.remote {
        Some(remote) => shoal_git::remote_ref(remote, default.name.as_str()),
        None => shoal_git::local_ref(&default.name),
    };
    let committed = committed_at(checkout, &commit).await?;
    Ok(queue_settings(committed.merge, &default.name))
}

/// The `[conflicts] sensitive` globs that the repository config at `commit`
/// lists. A candidate reads them at its base, so that rebuilding it from its
/// inputs gives the same result after the list changed on the default
/// branch.
pub async fn sensitive_at(checkout: &Path, commit: &CommitId) -> Result<Vec<String>> {
    Ok(committed_at(checkout, commit.as_str()).await?.sensitive)
}

async fn committed_at(checkout: &Path, commit: &str) -> Result<Committed> {
    let mut files = Vec::new();
    for path in WORKTREE_FILES {
        if let Some(text) = shoal_git::files::at_commit(checkout, commit, path).await? {
            files.push((path, text));
        }
    }
    ensure!(
        files.len() < 2,
        "{commit} has both {}; keep only one repository config",
        WORKTREE_FILES.join(" and ")
    );
    match files.pop() {
        Some((path, text)) => committed(Path::new(path), &text).with_context(|| {
            format!("could not read the merge queue's settings from {path} at {commit}")
        }),
        None => committed(Path::new(""), ""),
    }
}

fn queue_settings(merge: Merge, default_branch: &BranchName) -> Option<QueueSettings> {
    let method = merge.method.filter(|_| merge.queue.enabled)?;
    Some(QueueSettings {
        label: merge.queue.label,
        default_branch: default_branch.clone(),
        settings: Settings {
            batch_size: merge.queue.batch_size,
            method,
            checks: merge.queue.checks,
        },
    })
}

#[cfg(test)]
mod tests;
