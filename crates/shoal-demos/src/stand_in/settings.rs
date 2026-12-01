//! The demos a test configures, under the default global config.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_core::config::{Config, Effective, repo::ConfigLayers};

use super::Recorded;
use crate::{daemon::Settings, model::Space};

impl Settings for Recorded {
    fn space_settings<'a>(&'a self, _: &'a Space) -> BoxFuture<'a, Result<Effective>> {
        let mut layers = ConfigLayers::default();
        layers.worktree_file.demos = self.0.configured.lock().unwrap().clone();
        let settings = Config::default().resolve(&layers);
        Box::pin(async { settings })
    }
}
