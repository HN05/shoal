//! The configuration layers of a repository's spaces, and where its local
//! config file lives.
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use shoal_core::{
    config::{
        self, Config, Effective,
        repo::{ConfigLayers, Rejected, RepoConfig},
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
mod rejected;
mod resolution;
pub(crate) use rejected::RejectedConfigs;

impl Repositories {
    /// The repository's local config file.
    pub async fn local_config_path(&self, selector: impl Into<Selector>) -> Result<PathBuf> {
        let repo = self.repository(selector).await?;
        self.local_config_outside_checkouts(&repo.workspaces_dir)
            .await
    }

    /// Apply `changes` to the repository's local config, saving only a valid
    /// result. It holds the gate moves and removal take, so the file stays
    /// where the edit found it.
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
        daemon.followers().local_config_changed();
        Ok(LocalConfigEdit { config, backup })
    }

    /// [`Self::workspace_settings`] with the mode and rule files beside the
    /// global config, which a review's instructions and a launch's mode read,
    /// over the daemon's current global config.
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

    /// The secrets the webhook triggers of `repository`'s checkout file sign
    /// with, which fire whatever a workspace's own file says.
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

    /// Where the repository layers of `target` live, as
    /// [`Self::config_layers_for`] reads them, for a caller that checks them
    /// itself.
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

    /// The layers of a space outside a worktree in the repository `id`, with
    /// the file in its registered checkout; none for a space without one.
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

    /// The settings of `target` with the mode and rule files beside the
    /// global config, which a launch's mode may come from.
    pub async fn target_settings_with_templates(
        &self,
        daemon: &dyn Daemon,
        target: ConfigTarget,
    ) -> Result<Effective> {
        let config = self.config();
        let layers = self.config_layers_from(daemon, target, &config).await?;
        resolution::with_templates(&config, layers, &self.paths).await
    }

    /// The settings of `space` after every layer of [`Self::space_layers`],
    /// over the daemon's current global config.
    pub async fn space_settings(&self, daemon: &dyn Daemon, space: &Space) -> Result<Effective> {
        self.space_settings_from(daemon, &self.config(), space, None)
            .await
    }

    /// [`Self::space_settings`] with the mode and rule files beside the
    /// global config, which a launch's mode may come from; `repository` is
    /// the one an action is in.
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

    /// The settings of `space` after every layer of [`Self::space_layers`],
    /// over a global snapshot the caller also reads, so one operation never
    /// combines two versions; `repository` is the one an action is in.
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

    /// The settings of a space outside a worktree in the repository `id`, or
    /// the global config's alone for a space without one.
    pub async fn space_settings_in(&self, id: Option<&RepositoryId>) -> Result<Effective> {
        let config = self.config();
        resolution::settings(&config, self.repository_layers_in(id, &config).await?).await
    }

    /// The layers of the repository `selector` names, with the file in its
    /// registered checkout.
    async fn checkout_layers(&self, selector: Selector, config: &Config) -> Result<ConfigLayers> {
        let repo = self.repository(&selector).await?;
        let file = self.worktree_file(&repo.path).await?;
        self.config_layers(config, &repo.id, &repo.path, file).await
    }

    /// The config file the checkout of `repository` tracks, as TOML, which
    /// another machine reads it by before it has the repository.
    pub async fn tracked_config(&self, repository: &Repository) -> Result<String> {
        let (file, _, _, _) = self.worktree_file(&repository.path).await?;
        Ok(toml::to_string(&file)?)
    }

    /// The config file the repository of the space `selector` tracks, as
    /// [`Self::tracked_config`] reads it.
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

    /// The settings of a repository this machine has none of, whose
    /// `tracked` config another machine sent, over the global config.
    pub fn tracked_settings(&self, tracked: &str) -> Result<Effective> {
        let worktree_file = toml::from_str::<RepoConfig>(tracked)
            .context("the repository's config does not fit this machine's Shoal")?;
        let layers = ConfigLayers {
            worktree_file,
            ..Default::default()
        };
        (self.config()).resolve_with_template_files(&layers, &self.paths)
    }

    /// The config file and template files of the checkout or worktree at
    /// `path`, read under `FileAccess::checked`, since reading them waits
    /// on any privacy prompt for its volume.
    async fn worktree_file(&self, path: &Path) -> Result<LoadedFile> {
        self.file_access
            .checked(&self.notifications, path, load_worktree_file(path))
            .await
    }

    /// The local config file in the repository directory `directory`, unless
    /// a checkout or worktree lies where that file's directory belongs.
    async fn local_config_outside_checkouts(&self, directory: &Path) -> Result<PathBuf> {
        if let Some(occupant) = self.local_config_occupant(directory).await? {
            bail!(
                "{} is a checkout where the local config belongs; register it in another directory",
                occupant.display()
            );
        }
        Ok(config::repo::local_config_path(directory))
    }

    /// A checkout or worktree, recorded or not, that lies where the local
    /// config of the repository directory `directory` belongs: its tracked
    /// files are never local settings.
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

    /// The directory whose local config is a layer of `repository`'s
    /// spaces. Registration and workspace creation keep checkouts out of the
    /// local config's directory, so one there predates the local config,
    /// which therefore has nothing to hold, and edits refuse.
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
        (worktree_file, worktree_template_files, mut diagnostics, signing_secrets): LoadedFile,
    ) -> Result<ConfigLayers> {
        let repository = self.repository(repository_id).await?;
        let label = format!(
            "repository {}, worktree {}",
            repository.display_name(),
            worktree.display()
        );
        let directory = self.local_config_directory(repository).await?;
        let shared_path = directory.as_deref().map(config::repo::shared_config_path);
        let (shared_repository, shared_diagnostics, shared_signing) = match shared_path.clone() {
            Some(path) => off_runtime::run(move || config::repo::read_shared(&path)).await?,
            None => Default::default(),
        };
        let local_path = directory.as_deref().map(config::repo::local_config_path);
        let (local_config, local_template_files, local_diagnostics, local_signing_secrets) =
            match directory {
                Some(directory) => {
                    off_runtime::run(move || config::repo::read_local(&directory)).await?
                }
                None => Default::default(),
            };
        diagnostics.extend(shared_diagnostics);
        diagnostics.extend(local_diagnostics);
        let signing_secrets = [signing_secrets, shared_signing, local_signing_secrets]
            .into_iter()
            .flat_map(|excluded| {
                excluded
                    .withheld(&local_config.secrets)
                    .into_iter()
                    .chain(excluded.withheld(&shared_repository.secrets))
            })
            .collect();
        let parsed_diagnostics = diagnostics.clone();
        let layers = ConfigLayers {
            worktree_file,
            shared_repository,
            shared_path,
            local_config,
            worktree_template_files,
            local_template_files,
            diagnostics,
            worktree_path: Some(config::repo::worktree_config_path(worktree)),
            local_path,
            signing_secrets,
            ..Default::default()
        };
        let recovered = resolution::recover_layers(config, layers.clone()).await?;
        self.report_config_diagnostics(&label, &recovered, worktree, &parsed_diagnostics)
            .await;
        Ok(layers)
    }

    /// The workspace's settings after every layer: the local config, the
    /// worktree file and the global config.
    pub async fn workspace_settings(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
    ) -> Result<Effective> {
        self.workspace_settings_from(daemon, &self.config(), workspace)
            .await
    }

    /// [`Self::workspace_settings`] over a global snapshot the caller also
    /// reads, so one operation never combines two versions.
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

    /// The repository's settings after every layer, with the file in its
    /// registered checkout.
    pub async fn repository_settings(&self, id: &RepositoryId) -> Result<Effective> {
        self.repository_settings_from(&self.config(), id).await
    }

    /// [`Self::repository_settings`] with the mode and rule files beside the
    /// global config, which a launch's mode may come from.
    pub async fn repository_settings_with_templates(&self, id: &RepositoryId) -> Result<Effective> {
        let config = self.config();
        let layers = self.checkout_layers(id.into(), &config).await?;
        resolution::with_templates(&config, layers, &self.paths).await
    }

    /// [`Self::repository_settings`] over a global snapshot the caller also
    /// reads, so one operation never combines two versions.
    pub async fn repository_settings_from(
        &self,
        config: &Config,
        id: &RepositoryId,
    ) -> Result<Effective> {
        resolution::settings(config, self.checkout_layers(id.into(), config).await?).await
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
