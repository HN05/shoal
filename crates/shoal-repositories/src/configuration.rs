use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result, bail};
use shoal_core::{
    config::{
        self, Config, Effective,
        repo::{ConfigLayers, Contents, Rejected, RepoConfig},
    },
    config_file::edits::Edits,
    fsutil::off_runtime,
    repository::Selector,
};
use shoal_daemon_base::log;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    config::check::ConfigFiles,
    model::{LocalConfigEdit, Repository, Space, Workspace},
    protocol::ConfigTarget,
    space_names::SpaceSelector,
};

use crate::{Repositories, daemon::Daemon};

mod copies;
mod diagnostics;
mod kept;
mod rejected;
mod resolution;
mod upgrade;
pub(crate) use kept::KeptSettings;
pub(crate) use rejected::RejectedConfigs;

impl Repositories {
    pub async fn local_config_path(&self, selector: impl Into<Selector>) -> Result<PathBuf> {
        let repo = self.repository(selector).await?;
        self.local_config_outside_checkouts(&repo.workspaces_dir)
            .await
    }

    /// Saves only a valid result. It holds the gate moves and removal take, so
    /// the file stays where the edit found it.
    pub async fn edit_local_config(
        &self,
        daemon: &dyn Daemon,
        selector: impl Into<Selector>,
        shared: bool,
        changes: Vec<shoal_core::config_file::edits::Change>,
    ) -> Result<LocalConfigEdit> {
        self.apply_config_edits(daemon, selector, shared, Edits::Settings(changes))
            .await
    }

    pub async fn apply_config_edits(
        &self,
        daemon: &dyn Daemon,
        selector: impl Into<Selector>,
        shared: bool,
        changes: Edits,
    ) -> Result<LocalConfigEdit> {
        let _registry = self.claims.registry().await?;
        let repo = self.repository(selector).await?;
        self.ensure_available(&repo.id).await?;
        let path = (self.local_config_outside_checkouts(&repo.workspaces_dir)).await?;
        let path = if shared {
            config::repo::shared_config_path(&repo.workspaces_dir)
        } else {
            path
        };
        let (config, backup) = tokio::task::spawn_blocking(move || {
            shoal_core::config_file::edit(path, &changes, |edited| {
                config::repo::parse(edited)
                    .map(drop)
                    .context("invalid edited local config")
            })
        })
        .await??;
        daemon.followers().repository_config_changed();
        Ok(LocalConfigEdit { config, backup })
    }

    pub async fn workspace_settings_with_templates(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<Effective> {
        let config = self.config();
        let layers = self
            .workspace_layers_from(daemon, workspace, &config)
            .await?;
        resolution::with_templates(&config, layers, &self.paths).await
    }

    pub async fn workspace_layers(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<ConfigLayers> {
        self.workspace_layers_from(daemon, workspace, &self.config())
            .await
    }

    async fn workspace_layers_from(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        config: &Config,
    ) -> Result<ConfigLayers> {
        let (file, rejected) = match self.worktree_file(&workspace.path).await {
            Err(error) if Rejected::is(&error) => {
                self.report_rejected_config(daemon, workspace, &error).await;
                (Default::default(), Some(format!("{error:#}")))
            }
            read => {
                let file = read?;
                self.rejected_configs.forget(&workspace.id);
                (file, None)
            }
        };
        let mut layers = self
            .config_layers(config, workspace.repository_id(), &workspace.path, file)
            .await?;
        let signing_secrets = (self.withheld_signing_secrets(workspace, &layers)).await;
        layers.rejected_worktree_file = rejected;
        layers.signing_secrets.extend(signing_secrets);
        Ok(layers)
    }

    /// The secrets that `workspace`'s agents may not receive beyond those
    /// its own layers' triggers sign with: those of the checkout file's
    /// webhook triggers, which fire whatever the workspace's own file says.
    /// While that file cannot be read, its triggers could sign with any
    /// secret of the `local` config, the only ones a repository's trigger
    /// takes, so none of those reaches an agent until it reads.
    async fn withheld_signing_secrets(
        &self,
        workspace: &Workspace,
        layers: &ConfigLayers,
    ) -> BTreeSet<String> {
        match self
            .checkout_signing_secrets(workspace.repository_id())
            .await
        {
            Ok(signing) => signing,
            Err(error) => {
                log!(
                    "withholding the local config's secrets from {}'s agents: the checkout's triggers cannot be read: {error:#}",
                    workspace.id
                );
                layers
                    .local_config
                    .secrets
                    .keys()
                    .chain(layers.shared_repository.secrets.keys())
                    .cloned()
                    .collect()
            }
        }
    }

    async fn checkout_signing_secrets(
        &self,
        repository: &RepositoryId,
    ) -> Result<BTreeSet<String>> {
        let checkout = self.repository(repository).await?;
        let directory = checkout.path.clone();
        let load = off_runtime::run(move || config::repo::load(&directory));
        let (file, _) = self
            .file_access
            .checked(&self.notifications, &checkout.path, load)
            .await?;
        Ok((file.triggers.values())
            .filter_map(|trigger| trigger.signing_secret().map(str::to_owned))
            .collect())
    }

    /// The repository layer for `target`; a repository's file is the one in
    /// its registered checkout, which is a chat's too, and the global
    /// config has none.
    pub async fn config_layers_for(
        &self,
        daemon: &dyn Daemon,
        target: ConfigTarget,
    ) -> Result<ConfigLayers> {
        self.config_layers_from(daemon, target, &self.config())
            .await
    }

    pub async fn config_layers_from(
        &self,
        daemon: &dyn Daemon,
        target: ConfigTarget,
        config: &Config,
    ) -> Result<ConfigLayers> {
        match target {
            ConfigTarget::Global => Ok(ConfigLayers::default()),
            ConfigTarget::Space(selector) => {
                let space = daemon.spaces().space(&selector).await?;
                self.space_layers(daemon, &space, None, config).await
            }
            ConfigTarget::Repository(selector) => self.checkout_layers(selector, config).await,
        }
    }

    pub async fn config_files_for(
        &self,
        daemon: &dyn Daemon,
        target: ConfigTarget,
    ) -> Result<ConfigFiles> {
        let (repository, worktree) = match target {
            ConfigTarget::Global => return Ok(ConfigFiles::default()),
            ConfigTarget::Repository(selector) => (self.repository(selector).await?, None),
            ConfigTarget::Space(selector) => {
                let space = daemon.spaces().space(&selector).await?;
                let Some(id) = space.repository_id() else {
                    return Ok(ConfigFiles::default());
                };
                let worktree = space.to_workspace().map(|workspace| workspace.path.clone());
                (self.repository(id).await?, worktree)
            }
        };
        Ok(ConfigFiles {
            worktree: Some(worktree.unwrap_or_else(|| repository.path.clone())),
            repository: self.local_config_directory(repository).await?,
        })
    }

    /// The layers of `space`: a workspace's with the file in its worktree,
    /// any other space's with the file in the registered checkout of its
    /// repository, or for a space without one of `repository`, the one an
    /// action is in, else none.
    async fn space_layers(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        repository: Option<&RepositoryId>,
        config: &Config,
    ) -> Result<ConfigLayers> {
        match space.to_workspace() {
            Some(workspace) => self.workspace_layers_from(daemon, &workspace, config).await,
            None => {
                self.repository_layers_in(space.repository_id().or(repository), config)
                    .await
            }
        }
    }

    async fn repository_layers_in(
        &self,
        id: Option<&RepositoryId>,
        config: &Config,
    ) -> Result<ConfigLayers> {
        match id {
            Some(id) => self.checkout_layers(id.into(), config).await,
            None => Ok(ConfigLayers::default()),
        }
    }

    pub async fn target_settings_with_templates(
        &self,
        daemon: &dyn Daemon,
        target: ConfigTarget,
    ) -> Result<Effective> {
        let config = self.config();
        let layers = self.config_layers_from(daemon, target, &config).await?;
        resolution::with_templates(&config, layers, &self.paths).await
    }

    pub async fn space_settings(&self, daemon: &dyn Daemon, space: &Space) -> Result<Effective> {
        self.space_settings_from(daemon, &self.config(), space, None)
            .await
    }

    /// `repository` is the one an action is in.
    pub async fn space_settings_with_templates(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        repository: Option<&RepositoryId>,
    ) -> Result<Effective> {
        let config = self.config();
        let layers = self
            .space_layers(daemon, space, repository, &config)
            .await?;
        resolution::with_templates(&config, layers, &self.paths).await
    }

    /// Reads a global snapshot the caller also reads, so one operation never
    /// combines two versions. `repository` is the one an action is in.
    pub async fn space_settings_from(
        &self,
        daemon: &dyn Daemon,
        config: &Config,
        space: &Space,
        repository: Option<&RepositoryId>,
    ) -> Result<Effective> {
        resolution::settings(
            config,
            self.space_layers(daemon, space, repository, config).await?,
        )
        .await
    }

    pub async fn space_settings_in(&self, id: Option<&RepositoryId>) -> Result<Effective> {
        let config = self.config();
        resolution::settings(&config, self.repository_layers_in(id, &config).await?).await
    }

    async fn checkout_layers(&self, selector: Selector, config: &Config) -> Result<ConfigLayers> {
        let repo = self.repository(&selector).await?;
        if let Some(kept) = self.kept_checkout(&repo, config).await? {
            return Ok(kept.layers.parsed.clone());
        }
        self.read_checkout_layers(&repo, config).await
    }

    async fn read_checkout_layers(
        &self,
        repo: &Repository,
        config: &Config,
    ) -> Result<ConfigLayers> {
        let file = self.worktree_file(&repo.path).await?;
        self.config_layers(config, &repo.id, &repo.path, file).await
    }

    /// None when they cannot be kept: when `config` is no longer the
    /// daemon's, a file cannot be read or changes meanwhile, or the layers
    /// do not resolve.
    async fn kept_checkout(
        &self,
        repo: &Repository,
        config: &Config,
    ) -> Result<Option<Arc<kept::Kept>>> {
        let current = self.config();
        if !std::ptr::eq(&*current, config) {
            return Ok(None);
        }
        let local = self.local_config_directory(repo.clone()).await?;
        let Some(contents) = self.contents(&repo.path, local.as_deref()).await? else {
            return Ok(None);
        };
        let kept = match self.kept_settings.get(&repo.id, &current, &contents) {
            Some(kept) => kept,
            None => {
                let file = self.worktree_file(&repo.path).await?;
                let layers = resolution::load(config, local.clone(), &repo.path, file).await?;
                let settings = resolution::settings(config, layers.parsed.clone()).await;
                let after = self.contents(&repo.path, local.as_deref()).await?;
                let (Ok(settings), true) = (settings, after.as_ref() == Some(&contents)) else {
                    return Ok(None);
                };
                let kept = Arc::new(kept::Kept::new(current, contents, *layers, settings));
                let state = self.store.state();
                let registered =
                    |id: &_| shoal_store::repositories::repository(&state, id).is_some();
                (self.kept_settings).keep(repo.id.clone(), kept.clone(), registered);
                kept
            }
        };
        self.report_layers(repo, &repo.path, &kept.layers).await;
        Ok(Some(kept))
    }

    /// None when a file cannot be read.
    async fn contents(&self, worktree: &Path, local: Option<&Path>) -> Result<Option<Contents>> {
        let (path, local) = (worktree.to_owned(), local.map(Path::to_owned));
        let read = off_runtime::run(move || Ok(Contents::read(&path, local.as_deref()).ok()));
        (self.file_access)
            .checked(&self.notifications, worktree, read)
            .await
    }

    async fn report_layers(
        &self,
        repository: &Repository,
        worktree: &Path,
        layers: &resolution::LoadedLayers,
    ) {
        let label = format!(
            "repository {}, worktree {}",
            repository.display_name(),
            worktree.display()
        );
        self.report_config_diagnostics(
            &label,
            &layers.recovered,
            worktree,
            &layers.parsed.diagnostics,
        )
        .await;
    }

    /// Another machine reads it before it has the repository.
    pub async fn tracked_config(&self, repository: &Repository) -> Result<String> {
        let (file, _, _, _) = self.worktree_file(&repository.path).await?;
        Ok(toml::to_string(&file)?)
    }

    pub async fn space_tracked_config(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
    ) -> Result<String> {
        let space = daemon.spaces().space(selector).await?;
        let id = (space.repository_id().cloned())
            .with_context(|| format!("{} has no repository", space.name))?;
        self.tracked_config(&self.repository(&id).await?).await
    }

    pub fn tracked_settings(&self, tracked: &str) -> Result<Effective> {
        let worktree_file = toml::from_str::<RepoConfig>(tracked)
            .context("the repository's config does not fit this machine's Shoal")?;
        let layers = ConfigLayers {
            worktree_file,
            ..Default::default()
        };
        (self.config()).resolve_with_template_files(&layers, &self.paths)
    }

    /// Read under `FileAccess::checked`, since reading them waits on any privacy
    /// prompt for its volume.
    async fn worktree_file(&self, path: &Path) -> Result<LoadedFile> {
        self.file_access
            .checked(&self.notifications, path, load_worktree_file(path))
            .await
    }

    async fn local_config_outside_checkouts(&self, directory: &Path) -> Result<PathBuf> {
        if let Some(occupant) = self.local_config_occupant(directory).await? {
            bail!(
                "{} is a checkout where the local config belongs; register it in another directory",
                occupant.display()
            );
        }
        Ok(config::repo::local_config_path(directory))
    }

    /// A checkout or worktree that lies where the local config belongs. Its
    /// tracked files are never local settings.
    async fn local_config_occupant(&self, directory: &Path) -> Result<Option<PathBuf>> {
        let local = directory.join(config::repo::LOCAL_DIR);
        let git = local.join(".git");
        if off_runtime::run(move || Ok(std::fs::symlink_metadata(git).is_ok())).await? {
            return Ok(Some(local));
        }
        Ok(crate::contents::checkout_within(
            &self.store.state(),
            &local,
        ))
    }

    /// Registration and workspace creation keep checkouts out of the local
    /// config's directory, so one there predates the local config, which
    /// therefore has nothing to hold, and edits refuse.
    async fn local_config_directory(&self, repository: Repository) -> Result<Option<PathBuf>> {
        let directory = repository.workspaces_dir;
        let occupant = self.local_config_occupant(&directory).await?;
        Ok(occupant.is_none().then_some(directory))
    }

    async fn config_layers(
        &self,
        config: &Config,
        repository_id: &RepositoryId,
        worktree: &Path,
        file: LoadedFile,
    ) -> Result<ConfigLayers> {
        let repository = self.repository(repository_id).await?;
        let directory = self.local_config_directory(repository.clone()).await?;
        let layers = resolution::load(config, directory, worktree, file).await?;
        self.report_layers(&repository, worktree, &layers).await;
        Ok(layers.parsed)
    }

    pub async fn workspace_settings(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<Effective> {
        self.workspace_settings_from(daemon, &self.config(), workspace)
            .await
    }

    /// Reads a global snapshot the caller also reads, so one operation never
    /// combines two versions.
    pub async fn workspace_settings_from(
        &self,
        daemon: &dyn Daemon,
        config: &Config,
        workspace: &Workspace,
    ) -> Result<Effective> {
        let layers = self
            .workspace_layers_from(daemon, workspace, config)
            .await?;
        resolution::settings(config, layers).await
    }

    pub async fn repository_settings(&self, id: &RepositoryId) -> Result<Effective> {
        self.repository_settings_from(&self.config(), id).await
    }

    pub async fn repository_settings_with_templates(&self, id: &RepositoryId) -> Result<Effective> {
        let config = self.config();
        let layers = self.checkout_layers(id.into(), &config).await?;
        resolution::with_templates(&config, layers, &self.paths).await
    }

    /// Reads a global snapshot the caller also reads, so one operation never
    /// combines two versions.
    pub async fn repository_settings_from(
        &self,
        config: &Config,
        id: &RepositoryId,
    ) -> Result<Effective> {
        let repo = self.repository(id).await?;
        if let Some(kept) = self.kept_checkout(&repo, config).await? {
            return Ok(kept.settings.clone());
        }
        resolution::settings(config, self.read_checkout_layers(&repo, config).await?).await
    }
}

type LoadedFile = (
    RepoConfig,
    config::modes::Files,
    Vec<config::recovery::Diagnostic>,
    config::signing_secrets::Exclusions,
);

async fn load_worktree_file(path: &Path) -> Result<LoadedFile> {
    let path = path.to_owned();
    off_runtime::run(move || config::repo::read(&path)).await
}

#[cfg(test)]
mod tests;
