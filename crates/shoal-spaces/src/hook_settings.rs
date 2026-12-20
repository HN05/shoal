//! The executables and environment of a space's hooks.
use crate::Spaces;
use crate::daemon::Daemon;
use std::path::PathBuf;

use anyhow::Result;
use shoal_protocol::space_names::SpaceSelector;

use crate::config::hooks::HookCommand;
use crate::{
    hooks::{HookDirectory, HookKind},
    model::Workspace,
};

mod environment;
mod lease;

impl Spaces {
    pub async fn selected_workspace_hook(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        worktree: Option<&shoal_ids::worktree_ids::WorktreeId>,
        kind: HookKind,
    ) -> Result<Option<PathBuf>> {
        let workspace = self.workspace_at(selector, worktree).await?;
        self.workspace_hook(daemon, &workspace, kind).await
    }

    /// Resolves the executable in the directory the hook runs from.
    pub async fn workspace_hook(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        kind: HookKind,
    ) -> Result<Option<PathBuf>> {
        let layers = daemon.settings().workspace_layers(workspace).await?;
        let rejected = layers.rejected_worktree_file.clone();
        let files = lease::config_files(&self.paths, &layers);
        let config = self.config.current();
        let layers = Box::new(layers);
        let settings =
            shoal_core::fsutil::off_runtime::run(move || config.resolve(&layers).map(Box::new))
                .await?;
        lease::ensure_readable(kind, rejected.as_deref(), &settings.diagnostics, &files)?;
        let Some(command) = kind.command(&settings) else {
            return Ok(None);
        };
        let repository = daemon
            .repositories()
            .repository(crate::repository::Selector::from(workspace.repository_id()))
            .await?;
        // The caller renders the hook's [env] with the temporary directory,
        // which is gone after removal. Only the daemon creates its caches.
        crate::caches::directories(&repository, &settings.caches)?;
        if !matches!(kind, HookKind::PostRemove) {
            shoal_core::tmp_dirs::directory(&repository, &workspace.id)?;
        }
        let checkout = match kind.directory() {
            HookDirectory::Worktree => workspace.path.clone(),
            HookDirectory::Checkout => repository.path,
        };
        Ok(Some(
            kind.directory()
                .path(&workspace.path, &checkout)
                .join(command),
        ))
    }
}
