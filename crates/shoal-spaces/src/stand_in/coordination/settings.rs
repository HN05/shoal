//! The settings of spaces as coordination reads them.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::Space;

use crate::config::{Config, Effective};
use crate::stand_in::Recorded;

/// The global config under the repositories' local and worktree files.
impl shoal_coordination::daemon::Settings for Recorded {
    fn space_settings_in<'a>(
        &'a self,
        id: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>> {
        shoal_coordination::daemon::Settings::space_settings_in(&Absent, id)
    }

    fn space_settings_from<'a>(
        &'a self,
        config: &'a Config,
        space: &'a Space,
        repository: Option<&'a RepositoryId>,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(async move { config.resolve(&self.space_layers(space, repository).await?) })
    }
}
