//! The settings of the global config a test gives.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_ids::repository_ids::RepositoryId;

use super::Recorded;
use crate::config::Effective;
use crate::daemon::Settings;

impl Settings for Recorded {
    fn repository_settings<'a>(
        &'a self,
        _id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<Effective>> {
        let settings = self.settings_now();
        Box::pin(async move { settings })
    }
}
