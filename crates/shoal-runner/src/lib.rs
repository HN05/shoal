//! The triggers that start agents, and the CI jobs this machine runs. See
//! `docs/design/runner.md`.
use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_daemon_base::slow_record::SlowRecord;
use std::sync::Arc;

use shoal_core::config;
use shoal_daemon_base::{
    config_state::ConfigState, gates::Gates, log, notifications::Notifications,
};
use shoal_protocol::{paths::Paths, time};
use shoal_store::Store;

pub use migrations::SCHEMA;

pub mod actions_cache;
pub mod daemon;
pub mod jobs;
mod migrations;
pub mod triggers;

#[cfg(test)]
mod stand_in;
#[cfg(feature = "test-support")]
pub mod test_support;

pub struct Runner {
    store: Store,
    gates: Arc<Gates>,
    /// The slow units of work the daemon keeps, which this service's
    /// units join.
    slow_record: Arc<SlowRecord>,
    claims: Arc<Claims>,
    config: Arc<ConfigState>,
    notifications: Arc<Notifications>,
    forges: Arc<ForgeAccess>,
    records: Arc<dyn daemon::Records>,
    paths: Paths,
    triggers: triggers::Triggers,
    jobs: jobs::Runners,
    actions_cache: actions_cache::ActionsCache,
}

impl Runner {
    #[expect(
        clippy::too_many_arguments,
        reason = "what the runner shares with the daemon's other subsystems"
    )]
    pub fn new(
        store: Store,
        gates: Arc<Gates>,
        slow_record: Arc<SlowRecord>,
        claims: Arc<Claims>,
        config: Arc<ConfigState>,
        notifications: Arc<Notifications>,
        forges: Arc<ForgeAccess>,
        records: Arc<dyn daemon::Records>,
        paths: Paths,
    ) -> Self {
        Self {
            store,
            gates,
            slow_record,
            claims,
            config,
            notifications,
            forges,
            records,
            paths,
            triggers: Default::default(),
            jobs: Default::default(),
            actions_cache: Default::default(),
        }
    }

    fn config(&self) -> Arc<config::Config> {
        self.config.current()
    }
}

#[cfg(test)]
shoal_core::prepare_test_process!();
