//! The hooks that follow a space's agent, which run where that agent works.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_daemon_base::claims::ClaimMode;
use std::path::{Path, PathBuf};

use shoal_ids::space_ids::SpaceId;

use crate::{
    config::{Effective, hooks::HookCommand},
    hooks::{self, Hook, HookKind},
    model::Space,
    state::WorkspaceState,
};

impl Spaces {
    /// Skips a space a removal has, which runs its own hooks.
    pub async fn run_agent_exit_hook(
        &self,
        daemon: &dyn Daemon,
        space: &crate::model::Space,
        agent: &crate::agent::Agent,
        exit_code: Option<i32>,
        complete: bool,
    ) -> anyhow::Result<()> {
        if !self.agent_exit_space_ready(&space.id).await? {
            return Ok(());
        }
        let settings = daemon.settings().space_settings(space).await?;
        let Some(command) = Self::space_hook(space, HookKind::PostAgentExit, &settings) else {
            return Ok(());
        };
        let _resources = (self.claims).space_resources([&space.id], ClaimMode::Exclusive);
        let _resources = _resources.await?;
        // Recheck after excluding new transitions.
        if !self.agent_exit_space_ready(&space.id).await? {
            return Ok(());
        }
        self.verify_space(daemon, space).await?;
        let hook = Hook::PostAgentExit {
            agent,
            exit_code,
            complete,
        };
        (self.run_space_hook(daemon, hook, space, &settings, &command)).await
    }

    async fn agent_exit_space_ready(&self, id: &SpaceId) -> anyhow::Result<bool> {
        if self.space_removals.reserved(id) {
            return Ok(false);
        }
        let state = self.store.state();
        Ok(shoal_store::spaces::exists(&state, id)
            && (shoal_store::spaces::workspace_state(&state, id))
                .is_none_or(|state| state == WorkspaceState::Ready))
    }

    /// Resolved where the agent of `space` works.
    pub fn space_hook(space: &Space, kind: HookKind, settings: &Effective) -> Option<PathBuf> {
        (kind.command(settings)).map(|path| space.workdir.path().join(path))
    }

    /// `[env]` comes from the space's repository, or the global config for a
    /// space without one.
    pub async fn run_space_hook(
        &self,
        daemon: &dyn Daemon,
        hook: Hook<'_>,
        space: &Space,
        settings: &Effective,
        command: &Path,
    ) -> Result<()> {
        let repository = space.repository_id();
        let configured_env = (self.hook_environment(daemon, space, repository, settings)).await?;
        (hooks::run_detached(
            hook,
            space,
            command,
            (&self.paths, self.config.inherited()),
            &configured_env,
        ))
        .await
    }
}
