//! Renaming a workspace's branch.
use super::intent::{BranchIntent, ChangeKind};
use super::{super::super::target_checks, branch_name};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::refusal::{Reason, Refusal};
use crate::{git, model::Workspace};
use anyhow::{Result, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceSelector;

impl Spaces {
    pub async fn rename_branch(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        branch: &str,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Workspace> {
        let (workspace, repo, _held) = self
            .lock_branch_change(daemon, selector, caller_execution)
            .await?;
        let current = workspace.require_branch("renaming a branch")?.to_owned();
        self.verify_rename_source(daemon, &workspace, &repo.path)
            .await?;
        let new_name = branch_name(branch)?;
        if new_name == current {
            return Ok(workspace);
        }
        ensure!(
            !git::ref_exists(&repo.path, &git::local_ref(&new_name)).await?,
            Refusal::new(
                Reason::NameTaken,
                format!("local branch already exists: {branch}")
            )
        );
        let rename = async {
            git::branch::rename(&workspace.path, &current, &new_name).await?;
            Ok(())
        };
        let intent = BranchIntent {
            branch: new_name.clone(),
            kind: ChangeKind::Rename,
        };
        self.change_branch(daemon, &workspace, intent, caller_execution, rename)
            .await
    }

    async fn verify_rename_source(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        checkout: &std::path::Path,
    ) -> Result<()> {
        target_checks::ready(workspace, workspace.state).require()?;
        self.verify_worktree(daemon, workspace).await?;
        let recorded = workspace.require_branch("renaming a branch")?;
        let actual = git::head_branch(&workspace.path).await?;
        ensure!(
            actual.as_ref() == Some(recorded),
            "worktree is not on its recorded branch"
        );
        let default = git::default_branch::resolve(
            checkout,
            git::default_branch::DefaultBranchLookup::Cached,
        )
        .await?;
        ensure!(
            *recorded != default,
            "cannot rename the repository default branch"
        );
        ensure!(
            !git::worktrees(checkout, git::run_isolated)
                .await?
                .iter()
                .any(|tree| tree.is_branch(recorded) && tree.path != workspace.path),
            "branch is also checked out in another worktree"
        );
        Ok(())
    }
}
