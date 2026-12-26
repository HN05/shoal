//! The issues, PRs and CI runs spaces link, the polls that read them and
//! the watches that report them.
pub mod actions;
mod approved_push;
pub mod assignment;
pub mod branches;
mod checks;
mod ci;
pub mod daemon;
pub mod follow_ups;
pub mod forges;
pub mod head_statuses;
pub mod issue;
pub mod labels;
pub mod linked;
mod linking;
mod merge_path;
pub mod merge_queue;
mod merge_review;
pub mod merge_warning;
mod migrations;
pub mod operations;
pub mod place;
pub mod pr;
pub mod proposals;
pub mod pull_head;
mod pull_merge;
mod pull_opening;
pub mod pushes;
mod queue_status;
mod raw;
pub mod reads;
pub mod records;
mod relink;
mod revert;
mod run_approval;
pub mod runs;
pub mod space;
#[cfg(test)]
mod specs;
mod stable_hash;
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
    conditions::Condition, config_state::ConfigState, file_access::FileAccess,
    forge_access::ForgeAccess, gates::Gates, notifications::Notifications,
    shared_polls::SharedPolls, signals::Signals,
};
use shoal_store::Store;

pub struct Links {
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
    reverts: revert::Active,
    pull_openings: pull_opening::Active,
    approved_pushes: approved_push::Active,
    records: Arc<dyn daemon::Records>,
    shared_polls: Arc<SharedPolls>,
    poll_history: wait::background::history::History,
    observed: Arc<wait::sharing::Observed>,
    waits: wait::ActiveWaits,
    watch_starts: Arc<wait::starts::WatchStarts>,
    agent_settles: issue::agent_settles::AgentSettles,
    attested_statuses: head_statuses::AttestedStatuses,
    merge_queue_problems: merge_queue::driver::Problems,
    merge_queue_batches: merge_queue::driver::Batches,
    merge_queue_stalls: merge_queue::driver::Stalls,
    merge_queue_absences: merge_queue::driver::Absences,
    merge_queue_unworked: merge_queue::driver::Lasting<merge_queue::driver::Unworked>,
    merge_queue_failing: merge_queue::driver::Lasting<merge_queue::driver::Failing>,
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
            reverts: Default::default(),
            pull_openings: Default::default(),
            approved_pushes: Default::default(),
            records,
            shared_polls,
            poll_history: Default::default(),
            observed: Default::default(),
            waits: Default::default(),
            watch_starts: Default::default(),
            agent_settles: Default::default(),
            attested_statuses: Default::default(),
            merge_queue_problems: Default::default(),
            merge_queue_batches: Default::default(),
            merge_queue_stalls: Default::default(),
            merge_queue_absences: Default::default(),
            merge_queue_unworked: merge_queue::driver::Lasting::new(Condition::MergeQueueUnworked),
            merge_queue_failing: merge_queue::driver::Lasting::new(Condition::MergeQueueFailing),
        }
    }

    pub fn waits(&self) -> &wait::ActiveWaits {
        &self.waits
    }
}

#[cfg(test)]
shoal_core::prepare_test_process!();

#[cfg(any(test, feature = "test-support"))]
impl Links {
    /// What this machine shares with its network, for tests that stand in
    /// for the hub.
    pub fn shared_polls(&self) -> &SharedPolls {
        &self.shared_polls
    }
}
