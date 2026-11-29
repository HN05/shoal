//! The commit a workspace's worktree is at, checked against what Shoal
//! recorded of its branch.
use anyhow::{Context, Result, ensure};
use shoal_refs::CommitId;

use crate::git;
use crate::model::Workspace;

/// The workspace's HEAD: its branch's commit, checking it is still on the
/// branch, or for a workspace at a commit its detached HEAD, checking it is
/// still detached.
pub async fn current_head(workspace: &Workspace) -> Result<CommitId> {
    let (head, branch) = git::head_and_branch(&workspace.path)
        .await
        .context("cannot check the workspace's branch")?;
    match workspace.branch() {
        Some(recorded) => ensure!(
            branch.is_some_and(|branch| branch == *recorded),
            "workspace is not on its recorded branch"
        ),
        None => ensure!(
            branch.is_none(),
            "workspace is at a commit but its worktree is on a branch"
        ),
    }
    Ok(head)
}

#[cfg(test)]
mod tests;
