//! The settings of the workspace's repository, whose layers a test gives.
use anyhow::Result;
use futures_util::future::BoxFuture;

use super::Recorded;
use crate::{
    config::{Config, Effective},
    daemon::Settings,
    model::{Space, Workspace},
};

impl Settings for Recorded {
    fn settings<'a>(
        &'a self,
        config: &'a Config,
        _workspace: &'a Workspace,
    ) -> BoxFuture<'a, Result<Effective>> {
        let layers = self.layers.lock().unwrap().clone();
        Box::pin(async move { config.resolve(&layers) })
    }

    fn space_settings<'a>(
        &'a self,
        config: &'a Config,
        _space: &'a Space,
    ) -> BoxFuture<'a, Result<Effective>> {
        let layers = self.layers.lock().unwrap().clone();
        Box::pin(async move { config.resolve(&layers) })
    }
}
