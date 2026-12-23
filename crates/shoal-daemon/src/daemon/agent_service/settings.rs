//! The settings of spaces and repositories, as their config layers
//! resolve them.
use crate::config::Effective;
use crate::daemon::Manager;
use crate::model::Space;
use crate::model::Workspace;
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::daemon::Settings;
use shoal_ids::repository_ids::RepositoryId;

impl Settings for Manager {
    fn space_settings<'a>(&'a self, space: &'a Space) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(self.repositories.space_settings(self, space))
    }

    fn workspace_settings<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(self.repositories.workspace_settings(self, workspace))
    }

    fn workspace_settings_with_templates<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(
            self.repositories
                .workspace_settings_with_templates(self, workspace),
        )
    }

    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>> {
        Box::pin(self.repositories.repository_settings(id))
    }
}
