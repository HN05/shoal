//! Giving a workspace at a commit a new branch of the repository at its
//! HEAD, which makes it a branch workspace. See `docs/design/git.md`.
use super::intent::{BranchIntent, ChangeKind};
use super::{super::super::target_checks, branch_name};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::refusal::{Reason, Refusal};
use crate::{
    git,
    model::{Head, Repository, Workspace},
};
use anyhow::{Result, bail, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;

impl Spaces {
    /// Creating the branch the workspace is on already, as a retry after
    /// an interrupted creation does, returns it as it is.
    pub async fn create_branch(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        branch: &str,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Workspace> {
        let (workspace, repo, _held) = self
            .lock_branch_change(daemon, selector, caller_execution)
            .await?;
        let name = branch_name(branch)?;
        if let Head::Branch(current) = &workspace.head {
            if *current == name {
                return Ok(workspace);
            }
            bail!(
                "workspace {} has the branch {current}; shoal branch create gives a branch to a workspace at a commit",
                workspace.name
            );
        }
        self.verify_creation_source(daemon, &workspace).await?;
        ensure_branch_unused(&repo, &name).await?;
        let create = async {
            git::branch::create_at_head(&workspace.path, &name).await?;
            Ok(())
        };
        let intent = BranchIntent {
            branch: name.clone(),
            kind: ChangeKind::Create,
        };
        self.change_branch(daemon, &workspace, intent, caller_execution, create)
            .await
    }

    /// The worktree must be the workspace's own, at a detached HEAD.
    async fn verify_creation_source(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<()> {
        target_checks::ready(workspace, workspace.state).require()?;
        self.verify_worktree(daemon, workspace).await?;
        if let Some(checked_out) = git::checked_out_branch(&workspace.path).await? {
            bail!(
                "the worktree has the branch {checked_out} checked out, which Shoal does not record; run git switch --detach there, then retry"
            );
        }
        Ok(())
    }
}

/// Refuse a name that a local branch or a remote's branch already has, so
/// the new branch pushes to a branch of its own.
async fn ensure_branch_unused(repo: &Repository, name: &BranchName) -> Result<()> {
    ensure!(
        !git::branch::names_in_use(&repo.path).await?.contains(name),
        Refusal::new(
            Reason::NameTaken,
            format!("a local or remote branch is already named {name}")
        )
    );
    Ok(())
}
