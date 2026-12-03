//! How the daemon reaches the forges.
mod accounts;
mod blockers;
mod git_logins;
mod hosts;
mod memories;

use std::sync::Arc;

pub use hosts::{Change, ForgeHosts, learn_forge_pins};

use crate::{config_state::ConfigState, gates::Gates, store::Store};

pub struct ForgeAccess {
    store: Store,
    gates: Arc<Gates>,
    config: Arc<ConfigState>,
    memories: memories::ForgeMemories,
    /// The client every account's requests share, so each host has one
    /// connection pool.
    http: shoal_http::Client,
}

impl ForgeAccess {
    pub fn new(
        store: Store,
        gates: Arc<Gates>,
        config: Arc<ConfigState>,
        http: shoal_http::Client,
    ) -> Self {
        Self {
            store,
            gates,
            config,
            memories: Default::default(),
            http,
        }
    }

    /// Access that sends directly, without proxies, for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn without_proxies(store: Store, gates: Arc<Gates>, config: Arc<ConfigState>) -> Self {
        let http = shoal_http::Client::new(&shoal_http::Proxies::default())
            .expect("an HTTP client without proxies builds");
        Self::new(store, gates, config, http)
    }
}

#[cfg(test)]
mod tests;
