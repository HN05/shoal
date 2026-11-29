//! The settings of the repositories a test registers, under the default
//! global config.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::config::Config;
use shoal_ids::repository_ids::RepositoryId;

use super::Recorded;
use crate::daemon::Settings;

impl Settings for Recorded {
    /// Under the default global config, with the repository's local config
    /// as its layer.
    fn repository_settings<'a>(
        &'a self,
        id: &'a RepositoryId,
    ) -> BoxFuture<'a, Result<crate::config::Effective>> {
        let settings = self.local_config(id).and_then(|text| {
            let local_config = match text {
                Some(text) => crate::config::repo::parse(&text)?,
                None => Default::default(),
            };
            let layers = crate::config::repo::ConfigLayers {
                local_config,
                ..Default::default()
            };
            Config::from_toml("")?.resolve(&layers)
        });
        Box::pin(async { settings })
    }

    fn acts_on_global_config(&self) -> bool {
        true
    }
}
