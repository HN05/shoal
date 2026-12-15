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

impl Spaces {
    pub async fn selected_workspace_hook(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        kind: HookKind,
    ) -> Result<Option<PathBuf>> {
        let workspace = self.workspace(selector).await?;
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
        ensure_lease_hook_readable(kind, layers.rejected_worktree_file.as_deref())?;
        let config = self.config.current();
        let layers = Box::new(layers);
        let settings =
            shoal_core::fsutil::off_runtime::run(move || config.resolve(&layers).map(Box::new))
                .await?;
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

/// Refuses a lease hook while the worktree file, which may name it, is
/// `rejected`: a lease is kept until its release hook ran, so leases neither
/// come nor go without the file. Other hooks go with the ignored file.
fn ensure_lease_hook_readable(kind: HookKind, rejected: Option<&str>) -> Result<()> {
    if let (HookKind::PostResourceAcquire | HookKind::PreResourceRelease, Some(rejected)) =
        (kind, rejected)
    {
        anyhow::bail!(
            "the worktree's config file may name the {} hook, and the current format rejects it; fix the file first: {rejected}",
            kind.key()
        );
    }
    Ok(())
}
