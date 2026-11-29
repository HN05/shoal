//! The settings of the global config a test gives.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;

use super::Recorded;
use crate::config::Effective;
use crate::daemon::Settings;
use crate::model::Workspace;

impl Settings for Recorded {
    fn settings<'a>(&'a self, _workspace: &'a Workspace) -> BoxFuture<'a, Result<Effective>> {
        let settings = self.settings_now();
        Box::pin(async move { settings })
    }

    fn settings_with_templates<'a>(
        &'a self,
        _workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        let settings = self.settings_now();
        Box::pin(async move { settings })
    }

    fn repository_settings<'a>(
        &'a self,
        _id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Effective>> {
        let settings = self.settings_now();
        Box::pin(async move { settings })
    }
}
