//! The issues, PRs and CI runs spaces link, the polls that read them and
//! the watches that report them.
// Proving `Send` for a test's spawned `Links::restart_watches` future, which
// nests the forge client's, can pass the default limit of 128 depending on
// the order rustc evaluates the workspace's types in.
#![cfg_attr(test, recursion_limit = "256")]
pub mod actions;
pub mod branches;
mod checks;
mod ci;
pub mod daemon;
pub mod follow_ups;
pub mod forges;
pub mod issue;
pub mod linked;
mod linking;
mod merge_path;
mod merge_review;
pub mod merge_warning;
mod migrations;
pub mod place;
pub mod pr;
pub mod proposals;
pub mod pull_head;
pub mod pushes;
mod raw;
pub mod reads;
pub mod records;
mod relink;
mod revert;
mod run_approval;
pub mod runs;
pub mod space;
pub mod stack;
#[cfg(test)]
mod stand_in;
pub mod target;
mod verdict;
mod view;
pub mod wait;

use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::operations::Operations;
use shoal_daemon_base::slow_record::SlowRecord;
use std::sync::Arc;

pub use migrations::SCHEMA;

use shoal_daemon_base::{
    config_state::ConfigState, file_access::FileAccess, forge_access::ForgeAccess, gates::Gates,
    notifications::Notifications, shared_polls::SharedPolls, signals::Signals,
};
use shoal_store::Store;

pub struct Links {
    store: Store,
    gates: Arc<Gates>,
    /// The slow units of work the daemon keeps, which this service's
    /// units join.
    slow_record: Arc<SlowRecord>,
    claims: Arc<Claims>,
    config: Arc<ConfigState>,
    notifications: Arc<Notifications>,
    signals: Arc<Signals>,
    file_access: Arc<FileAccess>,
    forges: Arc<ForgeAccess>,
    operations: Arc<Operations>,
    records: Arc<dyn daemon::Records>,
    /// This machine's side of the polls the hub's machines share.
    shared_polls: Arc<SharedPolls>,
    taken_reads: wait::sharing::TakenReads,
    waits: wait::ActiveWaits,
    watch_starts: wait::starts::WatchStarts,
    agent_settles: issue::agent_settles::AgentSettles,
}

impl Links {
    #[expect(
        clippy::too_many_arguments,
        reason = "what the links share with the daemon's other subsystems"
    )]
    pub fn new(
        store: Store,
        gates: Arc<Gates>,
        slow_record: Arc<SlowRecord>,
        claims: Arc<Claims>,
        config: Arc<ConfigState>,
        notifications: Arc<Notifications>,
        signals: Arc<Signals>,
        file_access: Arc<FileAccess>,
        forges: Arc<ForgeAccess>,
        operations: Arc<Operations>,
        records: Arc<dyn daemon::Records>,
        shared_polls: Arc<SharedPolls>,
    ) -> Self {
        Self {
            store,
            gates,
            slow_record,
            claims,
            config,
            notifications,
            signals,
            file_access,
            forges,
            operations,
            records,
            shared_polls,
            taken_reads: Default::default(),
            waits: Default::default(),
            watch_starts: Default::default(),
            agent_settles: Default::default(),
        }
    }

    /// The running wait of each space.
    pub fn waits(&self) -> &wait::ActiveWaits {
        &self.waits
    }
}

#[cfg(test)]
shoal_core::prepare_test_process!();
