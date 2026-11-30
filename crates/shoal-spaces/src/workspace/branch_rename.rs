//! Renaming a workspace's Git branch through a stored rename intent, which
//! a retry reconciles with Git instead of repeating the ref change.
mod intent;

use super::super::target_checks;
use super::reservation::{Reservation, held};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::refusal::{Reason, Refusal};
use crate::{
    git,
    model::{Head, Workspace},
    state::WorkspaceState,
    store,
};
use anyhow::{Result, bail, ensure};
use intent::RenameIntent;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;

impl Spaces {
    pub async fn rename_branch(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        branch: &str,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Workspace> {
        let (initial, _completion) = self.lock_pr_gate(selector).await?;
        let (repo, _git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(initial.repository()))
            .await?;
        let workspace = self.workspace_by_id(&initial.id).await?;
        let _resources = self.gates.resource_guard(
            &workspace.id,
            if caller_execution.is_some() {
                super::super::gates::GuardMode::Shared
            } else {
                super::super::gates::GuardMode::Exclusive
            },
        )?;
        let workspace = self
            .finish_pending_rename(daemon, workspace, caller_execution)
            .await?;
        let current = workspace.require_branch("renaming a branch")?.to_owned();
        self.verify_rename_source(daemon, &workspace, &repo.path)
            .await?;
        git::check_branch_name(branch)?;
        ensure!(
            !git::branch::is_reserved_name(branch),
            "branch name is ambiguous as a Git revision: {branch}"
        );
        if branch == current {
            return Ok(workspace);
        }
        let (old_name, new_name) = (current.clone(), BranchName::from(branch));
        ensure!(
            !git::ref_exists(&repo.path, &git::local_ref(&new_name)).await?,
            Refusal::new(
                Reason::NameTaken,
                format!("local branch already exists: {branch}")
            )
        );
        let reserved = self
            .reserve_workspace_rename(&workspace, branch, caller_execution)
            .await?;
        let result = git::branch::rename(&workspace.path, &old_name, &new_name).await;
        // Git may have completed even if capturing its output failed, so
        // inspect the owned worktree instead of rolling back the ref change.
        if let Err(error) = self
            .finish_workspace_rename(daemon, &workspace, false)
            .await
        {
            let repair = format!(
                "rename needs repair: {error:#}; run shoal branch rename again to finish it"
            );
            let failed = WorkspaceState::Failed;
            (self.finish_lifecycle(reserved, failed, Some(repair))).await?;
            return Err(error);
        }
        (self.finish_lifecycle(reserved, WorkspaceState::Ready, None)).await?;
        self.touch(&workspace.id).await;
        result?;
        self.workspace_by_id(&workspace.id).await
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

    async fn reserve_workspace_rename(
        &self,
        workspace: &Workspace,
        branch: &str,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Reservation> {
        let workspace = workspace.clone();
        let intent = RenameIntent {
            branch: branch.to_owned().into(),
        };
        let (caller_execution, records) = (caller_execution.cloned(), self.records.clone());
        self.store
            .write(move |tx| {
                store::require_ready(tx, &workspace.id)?;
                ensure!(
                    (records.executions().other_executions(
                        tx,
                        Some(&workspace.id),
                        caller_execution.as_ref()
                    )?)
                    .is_empty(),
                    "workspace has other active or unknown executions; stop them before renaming"
                );
                super::availability::ensure_branch_available(
                    tx,
                    workspace.repository(),
                    Some(intent.branch.as_str()),
                    Some(&workspace.id),
                )?;
                intent.record(tx, &workspace.id)?;
                let (ready, reconciling) = ([WorkspaceState::Ready], WorkspaceState::Reconciling);
                held(Reservation::hold(tx, &workspace.id, &ready, reconciling)?)
            })
            .await
    }

    /// The caller holds the repository's Git gate and the workspace's
    /// resource guard, so the lifecycle is reserved in the store directly.
    async fn finish_pending_rename(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Workspace> {
        if self.rename_intent(&workspace.id).await?.is_none() {
            return Ok(workspace);
        }
        let reserved = self
            .reserve_rename_repair(&workspace, caller_execution)
            .await?;
        let finished = self
            .finish_workspace_rename(daemon, &workspace, false)
            .await;
        let (state, error) = match &finished {
            Ok(_) => (WorkspaceState::Ready, None),
            Err(error) => (
                WorkspaceState::Failed,
                Some(format!("rename needs repair: {error:#}")),
            ),
        };
        self.finish_lifecycle(reserved, state, error).await?;
        finished?;
        self.workspace_by_id(&workspace.id).await
    }

    /// Reserves without the resource guard, which the caller already holds.
    async fn reserve_rename_repair(
        &self,
        workspace: &Workspace,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Reservation> {
        let (id, workspace) = (workspace.id.clone(), workspace.clone());
        let (caller_execution, records) = (caller_execution.cloned(), self.records.clone());
        self.store
            .write(move |tx| {
                ensure!(
                    (records.executions().other_executions(
                        tx,
                        Some(&id),
                        caller_execution.as_ref()
                    )?)
                    .is_empty(),
                    "workspace has other active or unknown executions; stop them before renaming"
                );
                let state: WorkspaceState =
                    tx.query_row("SELECT state FROM workspaces WHERE id=?1", [&id], |row| {
                        row.get(0)
                    })?;
                target_checks::settled(&workspace, state).require()?;
                let settled = [WorkspaceState::Ready, WorkspaceState::Failed];
                held(Reservation::hold(
                    tx,
                    &id,
                    &settled,
                    WorkspaceState::Reconciling,
                )?)
            })
            .await
    }

    pub async fn ensure_no_pending_rename(&self, id: &SpaceId) -> Result<()> {
        let id = id.to_owned();
        self.store
            .read(move |db| store::ensure_no_pending_rename(db, &id))
            .await
    }

    /// The caller holds the repository's Git gate and has reserved the
    /// lifecycle. An unchanged branch cancels the intent; a completed Git
    /// rename commits it. Other HEADs and unverifiable ownership keep the
    /// intent for a person to repair.
    pub async fn finish_workspace_rename(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        reclaim: bool,
    ) -> Result<bool> {
        let Some(intent) = self.rename_intent(&workspace.id).await? else {
            return Ok(false);
        };
        let recorded = workspace.require_branch("renaming a branch")?;
        let actual = git::head_branch(&workspace.path)
            .await?
            .filter(|actual| actual == recorded || *actual == intent.branch);
        let Some(actual) = actual else {
            bail!(
                "unfinished rename expected branch {recorded} or {}; check out one of them, then retry",
                intent.branch
            );
        };
        if let Err(error) = self.verify_worktree(daemon, workspace).await {
            ensure!(
                reclaim,
                "unfinished rename ownership cannot be verified: {error:#}; check the worktree at {}, then reclaim it with shoal adopt {}",
                workspace.path.display(),
                workspace.path.display()
            );
            let mut candidate = workspace.clone();
            candidate.head = Head::Branch(actual.clone());
            self.reclaim_worktree(daemon, &candidate).await?;
        }
        if actual == intent.branch {
            self.commit_rename(workspace, intent).await?;
        } else {
            self.cancel_rename(&workspace.id).await?;
        }
        Ok(true)
    }
}
