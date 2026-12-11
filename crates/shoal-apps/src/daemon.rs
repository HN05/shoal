use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_interface_derive::interface;
use shoal_protocol::protocol::ConfigTarget;

use crate::config::repo::ConfigLayers;

#[interface]
pub trait Repositories: Send + Sync {
    fn config_layers(&self, target: ConfigTarget) -> BoxFuture<'_, Result<ConfigLayers>>;
}
