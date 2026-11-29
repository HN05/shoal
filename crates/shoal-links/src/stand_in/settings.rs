//! The settings under the config the test gives.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::config::Effective;
use shoal_daemon_base::Absent;
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::model::{Space, Workspace};

use super::StandIn;
use crate::{daemon::Settings, space::LinkSpace};

impl Settings for StandIn {
    fn acting_settings<'a>(&'a self, _: &'a LinkSpace) -> BoxFuture<'a, Result<Effective>> {
        let settings = self.given_settings();
        Box::pin(async { settings })
    }

    fn space_settings<'a>(&'a self, _: &'a Space) -> BoxFuture<'a, Result<Effective>> {
        let settings = self.given_settings();
        Box::pin(async { settings })
    }

    fn repository_settings<'a>(&'a self, id: &'a RepositoryId) -> BoxFuture<'a, Result<Effective>> {
        let settings = self.settings_of(id);
        Box::pin(async { settings })
    }

    fn settings_in<'a>(&'a self, id: Option<&'a RepositoryId>) -> BoxFuture<'a, Result<Effective>> {
        let settings = match id {
            Some(id) => self.settings_of(id),
            None => self.given_settings(),
        };
        Box::pin(async { settings })
    }

    fn workspace_settings<'a>(
        &'a self,
        workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        Absent.workspace_settings(workspace)
    }
}
