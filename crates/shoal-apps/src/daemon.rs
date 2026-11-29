//! What apps need of the rest of the daemon.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_interface_derive::interface;
use shoal_protocol::protocol::ConfigTarget;

use crate::config::repo::ConfigLayers;

/// The repositories whose config apps read.
#[interface]
pub trait Repositories: Send + Sync {
    /// The layers of config over the global config for `target`: none for
    /// the global config itself.
    fn config_layers(&self, target: ConfigTarget) -> BoxFuture<'_, Result<ConfigLayers>>;
}
