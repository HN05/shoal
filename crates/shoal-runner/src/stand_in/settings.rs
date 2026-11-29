//! The settings of the repository, from the tracked and local config a test
//! gives, for a daemon that acts on the global config.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::config::{Config, Effective, repo::ConfigLayers};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Workspace;

use super::Recorded;
use crate::daemon::Settings;

impl Settings for Recorded {
    fn repository_layers<'a>(&'a self, _: &'a RepositoryId) -> BoxFuture<'a, Result<ConfigLayers>> {
        let layers = self.layers();
        Box::pin(async move { layers })
    }

    fn repository_settings_from<'a>(
        &'a self,
        config: &'a Config,
        _: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Effective>> {
        let layers = self.layers();
        Box::pin(async move { config.resolve(&layers?) })
    }

    fn workspace_settings<'a>(&'a self, _: &'a Workspace) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(async move { self.config.current().resolve(&self.layers()?) })
    }

    fn acts_on_global_config(&self) -> bool {
        true
    }
}
