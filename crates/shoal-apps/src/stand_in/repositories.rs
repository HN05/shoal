//! A repository whose local config holds what a test gives.
use std::sync::Mutex;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::protocol::ConfigTarget;

use crate::{
    config::repo::{ConfigLayers, RepoConfig},
    daemon::Repositories,
};

/// The repositories, as one whose local config holds what a test gives.
#[derive(Default)]
pub(crate) struct StandIn {
    local_config: Mutex<RepoConfig>,
}

impl StandIn {
    /// Give the repository the local config `toml`.
    pub(crate) fn set_local_config(&self, toml: &str) {
        *self.local_config.lock().unwrap() = toml::from_str(toml).unwrap();
    }
}

impl Repositories for StandIn {
    fn config_layers(&self, target: ConfigTarget) -> BoxFuture<'_, Result<ConfigLayers>> {
        let layers = match target {
            ConfigTarget::Global => ConfigLayers::default(),
            ConfigTarget::Repository(_) | ConfigTarget::Space(_) => ConfigLayers {
                local_config: self.local_config.lock().unwrap().clone(),
                ..ConfigLayers::default()
            },
        };
        Box::pin(async { Ok(layers) })
    }
}
