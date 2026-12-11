//! Moving a workspace to a branch through a stored branch intent, which a
//! retry reconciles with Git instead of repeating the ref change: renaming
//! its branch, or giving a workspace at a commit a new one.
mod creation;
mod intent;

pub use intent::changing_branch;
pub(crate) use intent::{IntentKind, ensure_unchanging};
mod rename;

use super::super::target_checks;
use super::reservation::{Reservation, held};
use crate::Spaces;
use crate::daemon::Daemon;
use crate::{
    git,
    model::{Head, Repository, Workspace},
    state::WorkspaceState,
    store,
};
use anyhow::{Result, bail, ensure};
use intent::{BranchIntent, ChangeKind};
use shoal_daemon_base::claims::{Claim, ClaimMode};
use shoal_daemon_base::gates::Gate;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_refs::BranchName;

/// What a branch change holds while it runs: the workspace's item claim, its
/// repository's Git gate and its resources claim.
struct Held {
    _pr: Claim,
    _git: Gate,
    _resources: Claim,
}

impl Spaces {
    /// The workspace `selector` names, with an unfinished change of its
    /// branch finished, its repository, and the gates the change holds. A
    /// workspace process shares the resources claim with its own operations.
    async fn lock_branch_change(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<(Workspace, Repository, Held)> {
        let (initial, pr) = self.claim_workspace_items(selector).await?;
        let (repo, git) = daemon
            .repositories()
            .lock_repository(crate::repository::Selector::from(initial.repository_id()))
            .await?;
        let workspace = self.workspace_by_id(&initial.id).await?;
        let mode = match caller_execution {
            Some(_) => ClaimMode::Shared,
            None => ClaimMode::Exclusive,
        };
        let resources = self.claims.space_resources([&workspace.id], mode).await?;
        let workspace = self
            .finish_pending_change(daemon, workspace, caller_execution)
            .await?;
        let held = Held {
            _pr: pr,
            _git: git,
            _resources: resources,
        };
        Ok((workspace, repo, held))
    }

    /// Move `workspace` to the intent's branch by `change`, the Git
    /// commands that do it, under the stored intent. A change whose end
    /// cannot be told fails the workspace until its command runs again.
    async fn change_branch(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        intent: BranchIntent,
        caller_execution: Option<&ExecutionId>,
        change: impl Future<Output = Result<()>>,
    ) -> Result<Workspace> {
        let reserved = self
            .reserve_branch_change(workspace, intent, caller_execution)
            .await?;
        let result = change.await;
        // Git may have completed even if capturing its output failed, so
        // inspect the owned worktree instead of rolling back the ref change.
        if let Err(error) = self.finish_branch_change(daemon, workspace, false).await {
            let repair = format!(
                "branch change needs repair: {error:#}; run its shoal branch command again to finish it"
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

    async fn reserve_branch_change(
        &self,
        workspace: &Workspace,
        intent: BranchIntent,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Reservation> {
        let (workspace, abandon) = (workspace.clone(), self.abandoned());
        let (caller_execution, records) = (caller_execution.cloned(), self.records.clone());
        self.store
            .write(move |tx| {
                store::require_ready(&tx.read(), &workspace.id)?;
                ensure!(
                    (records.executions().other_executions(
                        &tx.state(),
                        Some(&workspace.id),
                        caller_execution.as_ref()
                    ))
                    .is_empty(),
                    "workspace has other active or unknown executions; stop them before changing its branch"
                );
                super::availability::ensure_branch_available(
                    tx,
                    workspace.repository_id(),
                    Some(intent.branch.as_str()),
                    Some(&workspace.id),
                )?;
                intent.record(tx, &workspace.id)?;
                let (ready, reconciling) = ([WorkspaceState::Ready], WorkspaceState::Reconciling);
                let hold = super::lifecycle::hold(tx, &workspace.id, &ready, reconciling, abandon);
                held(hold?)
            })
            .await
    }

    /// The caller holds the repository's Git gate and the workspace's
    /// resources claim, so the lifecycle is reserved in the store directly.
    async fn finish_pending_change(
        &self,
        daemon: &dyn Daemon,
        workspace: Workspace,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Workspace> {
        if self.branch_intent(&workspace.id).await?.is_none() {
            return Ok(workspace);
        }
        let reserved = self
            .reserve_change_repair(&workspace, caller_execution)
            .await?;
        let finished = self.finish_branch_change(daemon, &workspace, false).await;
        let (state, error) = match &finished {
            Ok(_) => (WorkspaceState::Ready, None),
            Err(error) => (
                WorkspaceState::Failed,
                Some(format!("branch change needs repair: {error:#}")),
            ),
        };
        self.finish_lifecycle(reserved, state, error).await?;
        finished?;
        self.workspace_by_id(&workspace.id).await
    }

    /// Reserves without the resources claim, which the caller already holds.
    async fn reserve_change_repair(
        &self,
        workspace: &Workspace,
        caller_execution: Option<&ExecutionId>,
    ) -> Result<Reservation> {
        let (id, workspace) = (workspace.id.clone(), workspace.clone());
        let (caller_execution, records) = (caller_execution.cloned(), self.records.clone());
        let abandon = self.abandoned();
        self.store
            .write(move |tx| {
                ensure!(
                    (records.executions().other_executions(
                        &tx.state(),
                        Some(&id),
                        caller_execution.as_ref()
                    ))
                    .is_empty(),
                    "workspace has other active or unknown executions; stop them before changing its branch"
                );
                let state: WorkspaceState =
                    tx.query_row("SELECT state FROM workspaces WHERE id=?1", [&id], |row| {
                        row.get(0)
                    })?;
                target_checks::settled(&workspace, state).require()?;
                let settled = [WorkspaceState::Ready, WorkspaceState::Failed];
                let reconciling = WorkspaceState::Reconciling;
                held(super::lifecycle::hold(tx, &id, &settled, reconciling, abandon)?)
            })
            .await
    }

    pub async fn ensure_no_pending_rename(&self, id: &SpaceId) -> Result<()> {
        ensure_unchanging(&self.store.state(), id)
    }

    /// The caller holds the repository's Git gate and has reserved the
    /// lifecycle. A worktree still on the recorded head cancels the
    /// intent; one on the intended branch commits it. Other HEADs and
    /// unverifiable ownership keep the intent for a person to repair.
    pub async fn finish_branch_change(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        reclaim: bool,
    ) -> Result<bool> {
        let Some(intent) = self.branch_intent(&workspace.id).await? else {
            return Ok(false);
        };
        let actual = git::checked_out_branch(&workspace.path).await?;
        let moved = actual.as_ref() == Some(&intent.branch);
        if !moved && actual.as_ref() != workspace.branch() {
            bail!(
                "unfinished branch change expected {} or branch {}; check out one of them, then retry",
                recorded_head(&workspace.head),
                intent.branch
            );
        }
        if let Err(error) = self.verify_worktree(daemon, workspace).await {
            ensure!(
                reclaim,
                "unfinished branch change's ownership cannot be verified: {error:#}; check the worktree at {}, then reclaim it with shoal adopt {}",
                workspace.path.display(),
                workspace.path.display()
            );
            let mut candidate = workspace.clone();
            if let Some(actual) = actual {
                candidate.head = Head::Branch(actual);
            }
            self.reclaim_worktree(daemon, &candidate).await?;
        }
        if let (ChangeKind::Rename, Some(recorded)) = (intent.kind, workspace.branch()) {
            let (kept, dropped) = match moved {
                true => (&intent.branch, recorded),
                false => (recorded, &intent.branch),
            };
            git::settle_push_refspecs(&workspace.path, kept, dropped).await?;
        }
        if let (false, ChangeKind::PullHead) = (moved, intent.kind) {
            git::fork_head::forget_uncreated(&workspace.path, &intent.branch).await?;
        }
        match (moved, intent.kind) {
            (true, ChangeKind::Rename) => self.commit_rename(workspace, intent).await?,
            (true, ChangeKind::Create | ChangeKind::PullHead) => {
                self.commit_creation(workspace, intent).await?
            }
            (false, _) => self.cancel_branch_change(&workspace.id).await?,
        }
        Ok(true)
    }
}

/// The head a workspace records, as a branch change's repair names it.
fn recorded_head(head: &Head) -> String {
    match head {
        Head::Branch(branch) => format!("branch {branch}"),
        Head::Commit(_) => "a detached HEAD".to_owned(),
    }
}

/// `branch` as a branch name, refusing one Git would read as something
/// else.
fn branch_name(branch: &str) -> Result<BranchName> {
    shoal_refs::check_branch_name(branch)?;
    ensure!(
        !git::branch::is_reserved_name(branch),
        "branch name is ambiguous as a Git revision: {branch}"
    );
    Ok(BranchName::from(branch))
}

#[cfg(test)]
mod tests;
