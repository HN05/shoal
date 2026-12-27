//! The daemon's registered repositories, as `docs/design/repositories.md`
//! describes them.
use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_daemon_base::slow_record::SlowRecord;
use std::sync::Arc;

use shoal_core::{config, paths::Paths, process};
use shoal_daemon_base::{
    config_state::ConfigState, file_access::FileAccess, gates::Gates, notifications::Notifications,
};
use shoal_store::Store;

pub use migrations::SCHEMA;
pub use removal::ForeignWorktrees;

mod caches;
pub mod configuration;
mod contents;
pub mod contributions;
pub mod daemon;
mod earlier_review_runs;
mod migrations;
pub mod moves;
mod numbers;
mod operations;
pub mod origins;
pub mod records;
pub mod registration;
pub(crate) mod removal;
pub mod root;
pub mod seed;
pub mod spotlight;
#[cfg(test)]
mod stand_in;
pub mod sync;
mod temporary_caches;
#[cfg(feature = "test-support")]
mod test_support;
mod uses;
pub mod worktree_owner;

pub struct Repositories {
    store: Store,
    gates: Arc<Gates>,
    slow_record: Arc<SlowRecord>,
    claims: Arc<Claims>,
    config: Arc<ConfigState>,
    notifications: Arc<Notifications>,
    file_access: Arc<FileAccess>,
    forges: Arc<ForgeAccess>,
    paths: Paths,
    inventories: process::identity::Inventories,
    records: Arc<dyn daemon::Records>,
    contribution_holds: contributions::holds::ContributionHolds,
    rejected_configs: configuration::RejectedConfigs,
    kept_settings: configuration::KeptSettings,
    seeds: seed::state::Seeds,
    syncs: sync::Syncs,
}

impl Repositories {
    #[expect(
        clippy::too_many_arguments,
        reason = "what the repositories share with the daemon's other subsystems"
    )]
    pub fn new(
        store: Store,
        gates: Arc<Gates>,
        slow_record: Arc<SlowRecord>,
        claims: Arc<Claims>,
        config: Arc<ConfigState>,
        notifications: Arc<Notifications>,
        file_access: Arc<FileAccess>,
        forges: Arc<ForgeAccess>,
        paths: Paths,
        inventories: process::identity::Inventories,
        records: Arc<dyn daemon::Records>,
    ) -> Self {
        Self {
            store,
            gates,
            slow_record,
            claims,
            config,
            notifications,
            file_access,
            forges,
            paths,
            inventories,
            records,
            contribution_holds: Default::default(),
            rejected_configs: Default::default(),
            kept_settings: Default::default(),
            seeds: Default::default(),
            syncs: Default::default(),
        }
    }

    fn config(&self) -> Arc<config::Config> {
        self.config.current()
    }
}

#[cfg(test)]
shoal_core::prepare_test_process!();
