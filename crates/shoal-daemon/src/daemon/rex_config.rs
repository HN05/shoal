//! The Lua layers of Shoal's dedicated Rex server, which the daemon applies
//! as it starts and as its config reloads.
use std::sync::Arc;

use anyhow::Result;
use shoal_core::config::RexLayer;
use shoal_daemon_base::{
    alerts::NewAlert,
    notifications::{About, AlertKind},
};

use crate::{
    daemon::{Manager, environment::configured_default_host, log},
    sessions::HostName,
};

impl Manager {
    /// Point the dedicated Rex server at the Lua layers the global config
    /// names, and have a running server read them.
    pub(crate) async fn apply_rex_config(&self) -> Result<()> {
        let config = self.config();
        let inherited = self.config_state.inherited();
        let layers = RexLayer::all(&self.paths, config.inherits_rex_config(), inherited);
        let dedicated = configured_default_host(&config) == Some(HostName::Rex);
        shoal_terminal::managed_rex::apply(&self.paths.state, &layers, dedicated).await
    }
}

/// Apply the Rex layers once as the daemon starts, alerting the user to an
/// error the server's previous config outlives.
pub(super) async fn apply_at_start(manager: Arc<Manager>) {
    let Err(error) = manager.apply_rex_config().await else {
        return;
    };
    log!("Rex config: {error:#}");
    let alert = NewAlert::shoal(
        AlertKind::ConfigIgnored,
        About::named(None),
        format!("{error:#}"),
    );
    manager.notifications.notify_user(alert).await;
}

#[cfg(test)]
mod tests;
