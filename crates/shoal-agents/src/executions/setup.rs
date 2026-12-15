use super::PreparedExecution;
use crate::Agents;
use crate::daemon::Daemon;
use crate::hooks::HookKind;
use crate::model::{CopiedFrom, CopyIgnored, Workspace};
use anyhow::{Context, Result, ensure};
use shoal_daemon_base::claims::ClaimMode;
use shoal_protocol::space_names::SpaceSelector;

impl Agents {
    pub(super) async fn prepare_setup(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<PreparedExecution> {
        (self.claims).wait_for_creation(&workspace.id).await?;
        let git_guard = self.gates.lock_git(workspace.repository_id()).await;
        self.claims.wait_for_creation(&workspace.id).await?;
        let current = daemon
            .spaces()
            .space(&SpaceSelector::id(&workspace.id))
            .await?;
        let workspace = current
            .to_workspace()
            .context("the space no longer has a worktree")?;
        let workspace = &workspace;
        daemon
            .lifecycles()
            .ensure_no_pending_rename(&workspace.id)
            .await?;
        let setup_cmd = daemon
            .hooks()
            .workspace_hook(workspace, HookKind::Setup)
            .await?;
        let pre_setup = daemon
            .hooks()
            .workspace_hook(workspace, HookKind::PreSetup)
            .await?;
        let setup = &daemon.settings().workspace_settings(workspace).await?.setup;
        let copy_ignored = (setup.copy_ignored
            && !(workspace.copied_from.as_ref()).is_some_and(CopiedFrom::took_files))
        .then(|| CopyIgnored {
            exclude: setup.copy_ignored_exclude.clone(),
        });
        ensure!(
            setup_cmd.is_some()
                || pre_setup.is_some()
                || copy_ignored.is_some()
                || workspace.setup_skipped,
            "no setup configured; set setup.command, hooks.pre_setup or setup.copy_ignored"
        );
        let mode = if pre_setup.is_some() {
            ClaimMode::Exclusive
        } else {
            ClaimMode::Shared
        };
        let resources = self.claims.space_resources([&workspace.id], mode).await?;
        Ok(PreparedExecution {
            setup_cmd,
            copy_ignored,
            pre_setup,
            registration_guard: Some(git_guard),
            resources: Some(resources),
            ..Default::default()
        })
    }
}
