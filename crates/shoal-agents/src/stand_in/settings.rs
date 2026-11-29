//! The settings of the spaces and repositories a test records, under the
//! service's global config and the local config a test gives.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::config::{Effective, repo::ConfigLayers};
use shoal_daemon_base::Absent;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::{Space, Workspace};

use super::Recorded;
use crate::daemon::Settings;

impl Settings for Recorded {
    fn space_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>> {
        let settings = self.settings(space.repository_id.as_ref());
        Box::pin(async { settings })
    }

    fn workspace_settings<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        let settings = self.settings(Some(workspace.repository()));
        Box::pin(async { settings })
    }

    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>> {
        let settings = self.settings(Some(id));
        Box::pin(async { settings })
    }

    fn repository_layers<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<ConfigLayers>> {
        let layers = self.repository_layers.lock().unwrap().get(id).cloned();
        Box::pin(async { Ok(layers.unwrap_or_default()) })
    }

    fn workspace_settings_with_templates<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        Absent.workspace_settings_with_templates(workspace)
    }
}
