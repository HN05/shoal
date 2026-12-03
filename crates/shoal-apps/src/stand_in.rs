//! The service over a stand-in for the rest of the daemon, which the tests
//! of apps build.
use std::sync::Arc;

use shoal_daemon_base::config_state::ConfigState;

use crate::{Apps, config::Config};

mod repositories;

use repositories::StandIn;

/// The schemas beside core that the stores of the subsystem's tests keep.
pub(crate) const TESTED: shoal_store::Schemas = &[&crate::SCHEMA, &shoal_daemon_base::SCHEMA];

/// The service over a stand-in daemon.
pub(crate) struct Fixture {
    _root: tempfile::TempDir,
    pub(crate) apps: Apps,
    pub(crate) config: Arc<ConfigState>,
    pub(crate) daemon: StandIn,
}

impl Fixture {
    pub(crate) async fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("state.db");
        let store = shoal_store::test_support::unsynced_store_with(path, TESTED)
            .await
            .unwrap();
        let config = Arc::new(ConfigState::new(Config::default(), Default::default()));
        Self {
            _root: root,
            apps: Apps::new(store, config.clone()),
            config,
            daemon: StandIn::default(),
        }
    }

    /// Publish `toml` as the global config.
    pub(crate) fn configure(&self, toml: &str) {
        self.config.publish(Config::from_toml(toml).unwrap());
    }
}
