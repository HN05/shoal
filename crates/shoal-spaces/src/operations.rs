use std::{collections::BTreeMap, sync::Arc};

use anyhow::{Result, bail, ensure};
use shoal_daemon_base::callers::Caller;
use shoal_ids::worktree_ids::WorktreeId;
use shoal_protocol::protocol::operations::{OperationSpec, Preparation};
use shoal_protocol::space_names::SpaceSelector;

use crate::{Spaces, daemon::Daemon, model::Workspace};

impl Spaces {
    /// The scope check already narrowed a scoped caller's workspace to an ID.
    pub async fn start_operation(
        &self,
        daemon: &Arc<dyn Daemon>,
        spec: OperationSpec,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        match spec {
            OperationSpec::Prepare {
                workspace,
                worktree,
                steps,
            } => {
                let target = (&workspace, worktree.as_ref());
                (self.start_preparation_at(daemon, target, steps, env, caller)).await
            }
            OperationSpec::Merge { workspace, options } => {
                let workspace = self.workspace(&workspace).await?;
                (self.start_merge(daemon, &workspace, options, env, caller)).await
            }
            OperationSpec::Unmerge { workspace } => {
                let workspace = self.unmerge_workspace(&workspace).await?;
                (self.start_unmerge(daemon, &workspace, env, caller)).await
            }
            OperationSpec::OpenPull { .. }
            | OperationSpec::Push { .. }
            | OperationSpec::Move { .. }
            | OperationSpec::FinishMove { .. }
            | OperationSpec::Revert { .. } => {
                bail!("{} starts with its own request", spec.kind())
            }
        }
    }

    /// Takes no agent or PR step for a worktree the space only holds, since
    /// neither belongs to it.
    async fn start_preparation_at(
        &self,
        daemon: &Arc<dyn Daemon>,
        (selector, worktree): (&SpaceSelector, Option<&WorktreeId>),
        steps: Preparation,
        env: Option<BTreeMap<String, String>>,
        caller: &Caller,
    ) -> Result<String> {
        let workspace = self.workspace_at(selector, worktree).await?;
        self.ensure_held(&workspace, worktree)?;
        if worktree.is_some() {
            ensure!(
                steps.agent.is_none() && steps.waiting.is_none() && steps.pr.is_none(),
                "a worktree {} writes without working there takes no agent or PR",
                workspace.name
            );
        }
        let prepared = (&workspace, worktree.cloned());
        (self.start_preparation(daemon, prepared, steps, env, caller)).await
    }

    pub(crate) fn ensure_held(
        &self,
        workspace: &Workspace,
        worktree: Option<&WorktreeId>,
    ) -> Result<()> {
        let own = shoal_store::spaces::worktree_of(&self.store.state(), &workspace.id);
        ensure!(
            worktree.is_none() || worktree != own.as_ref(),
            "{} works in worktree w{}; prepare it without naming a worktree",
            workspace.name,
            workspace.repository.worktree.number
        );
        Ok(())
    }
}
