use anyhow::{Context, Result, ensure};
use shoal_refs::CommitId;

use crate::git;
use crate::model::Workspace;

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
