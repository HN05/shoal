//! The settings of spaces, from the config the fixture publishes and the
//! repositories' files.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::{Space, Workspace};
use shoal_protocol::protocol::ConfigTarget;

use crate::config::repo::ConfigLayers;
use crate::config::{Config, Effective};
use crate::daemon::Settings;
use crate::stand_in::Recorded;

/// The global config under the repositories' local and worktree files.
impl Settings for Recorded {
    fn acting_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(async move {
            self.config
                .current()
                .resolve(&self.space_layers(space, None).await?)
        })
    }

    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(async move {
            self.config
                .current()
                .resolve(&self.layers(Some(id), None).await?)
        })
    }

    fn repository_settings_with_templates<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(async move {
            let layers = self.layers(Some(id), None).await?;
            self.config
                .current()
                .resolve_with_template_files(&layers, &self.paths)
        })
    }

    fn space_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(async move {
            self.config
                .current()
                .resolve(&self.space_layers(space, None).await?)
        })
    }

    fn space_settings_with_templates<'a>(
        &'a self,
        space: &'a Space,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>> {
        Settings::space_settings_with_templates(&Absent, space, repository)
    }

    fn target_settings_with_templates(
        &self,
        target: ConfigTarget,
    ) -> BoxFuture<'_, Result<Effective>> {
        Box::pin(async move {
            let layers = match target {
                ConfigTarget::Global => ConfigLayers::default(),
                ConfigTarget::Space(selector) => {
                    let space = self.spaces().space(&selector).await?;
                    self.space_layers(&space, None).await?
                }
                ConfigTarget::Repository(selector) => {
                    let repository = self.find_repository(selector).await?;
                    self.layers(Some(&repository.id), Some(&repository.path))
                        .await?
                }
            };
            self.config
                .current()
                .resolve_with_template_files(&layers, &self.paths)
        })
    }

    fn tracked_settings(&self, tracked: &str) -> Result<Effective> {
        Settings::tracked_settings(&Absent, tracked)
    }

    fn workspace_layers<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<ConfigLayers>> {
        Box::pin(async move {
            self.layers(Some(workspace.repository_id()), Some(&workspace.path))
                .await
        })
    }

    fn workspace_settings<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(async move {
            let layers = self
                .layers(Some(workspace.repository_id()), Some(&workspace.path))
                .await?;
            self.config.current().resolve(&layers)
        })
    }

    fn workspace_settings_from<'a>(
        &'a self,
        config: &'a Config,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(async move {
            config.resolve(
                &self
                    .layers(Some(workspace.repository_id()), Some(&workspace.path))
                    .await?,
            )
        })
    }

    fn workspace_settings_with_templates<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(async move {
            let layers = self
                .layers(Some(workspace.repository_id()), Some(&workspace.path))
                .await?;
            self.config
                .current()
                .resolve_with_template_files(&layers, &self.paths)
        })
    }

    fn space_settings_in<'a>(
        &'a self,
        id: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(async move { self.config.current().resolve(&self.layers(id, None).await?) })
    }
}
