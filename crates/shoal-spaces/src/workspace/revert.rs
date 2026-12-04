//! Reverting a merged PR's merge in a workspace's worktree, as `shoal pr
//! revert` does where the forge cannot.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::forge::items::revert::MergedPull;
use crate::{git, model::Workspace, state::WorkspaceState};
use anyhow::{Result, bail};
use shoal_protocol::space_names::SpaceSelector;

use git::revert::{Merge, Merged, Reverted};

impl Spaces {
    /// Commit the revert of `merged`'s merge with `message`. The lifecycle
    /// reservation and the repository's Git gate exclude removal, renames
    /// and restores meanwhile. A worktree that is no longer the recorded
    /// one, or is off its branch, is refused before Git changes anything,
    /// and a revert that conflicts is abandoned.
    pub async fn revert_merge(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        merged: &MergedPull,
        message: &str,
    ) -> Result<()> {
        let id = self.workspace(selector).await?.id;
        let reserved = self
            .reserve_lifecycle(&id, WorkspaceState::Updating)
            .await?;
        let workspace = self.workspace_by_id(&id).await?;
        let state = reserved.previous();
        let result = (self.revert(daemon, &workspace, state, (merged, message))).await;
        (self.release_lifecycle(reserved, workspace.error.clone())).await?;
        result
    }

    async fn revert(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        state: WorkspaceState,
        (merged, message): (&MergedPull, &str),
    ) -> Result<()> {
        crate::target_checks::ready(workspace, state).require()?;
        let branch = workspace.require_branch("reverting a merge")?;
        let _git = self.gates.lock_git(workspace.repository()).await;
        self.verify_checkout(daemon, workspace, Some(branch.as_str()))
            .await?;
        let facts = Merged {
            merge_commit: &merged.merge_commit,
            head: &merged.head,
            commits: &merged.commits,
            head_ref: merged.head_ref.as_deref(),
        };
        let merge = Merge::of(&workspace.path, &facts).await?;
        outcome(git::revert::revert(&workspace.path, &merge, message).await?)
    }
}

/// A revert that conflicts needs a person or an agent to resolve.
fn outcome(reverted: Reverted) -> Result<()> {
    match reverted {
        Reverted::Committed => Ok(()),
        Reverted::Conflicts(paths) => bail!(
            "the base branch has changed these files since the merge: {}",
            paths.join(", ")
        ),
    }
}

#[cfg(test)]
mod tests;
