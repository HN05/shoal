//! Local reviews, reviews a space writes and the gate agent, as
//! `docs/design/reviews.md` describes them.
use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_daemon_base::operations::Operations;
use shoal_daemon_base::slow_record::SlowRecord;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use shoal_core::{ai, config, env, fsutil, git, process, reviews, shoal_dirs};
use shoal_daemon_base::{gates::Gates, log};
use shoal_forge_types as forge;
#[cfg(test)]
use shoal_protocol::time;
use shoal_protocol::{agent, model, paths::Paths, validate};
use shoal_store::Store;
use tokio::sync::{Notify, watch};

#[cfg(test)]
use shoal_core::test_support;

mod answer;
mod carried;
mod checkouts;
mod choosing;
mod code;
pub mod daemon;
mod delivery;
pub mod false_positives;
pub mod findings;
pub mod gate;
pub mod history;
mod migrations;
pub mod oneshot;
mod post;
mod queue;
pub mod required;
pub mod reviewer;
mod run;
mod run_writes;
mod scope;
#[cfg(test)]
mod stand_in;
pub mod store;
mod view;
pub mod written;

use checkouts::HeldCheckout;
use daemon::{Records, Requests};
use reviews::ReviewId;

pub use migrations::SCHEMA;
pub use run::run;

pub struct Reviews {
    store: Store,
    gates: Arc<Gates>,
    /// The slow units of work the daemon keeps, which this service's
    /// units join.
    slow_record: Arc<SlowRecord>,
    claims: Arc<Claims>,
    forges: Arc<ForgeAccess>,
    operations: Arc<Operations>,
    records: Arc<dyn Records>,
    requests: Arc<dyn Requests>,
    /// The daemon's paths: the home directory an agent's launch
    /// environment is laid over, and the state directory a gate run's
    /// `shoal` commands reach the daemon through.
    paths: Paths,
    /// The environment the daemon inherited, whose Shoal variables and
    /// secrets one-shot runs leave out.
    inherited: env::Environment,
    /// Wakes the scheduler when a review is queued.
    queued: Notify,
    /// Stops each review that has started to run.
    cancels: Mutex<HashMap<ReviewId, Arc<watch::Sender<bool>>>>,
    /// The running reviews the machine's sleep or pause stopped, until
    /// each is queued again.
    slept: Mutex<std::collections::HashSet<ReviewId>>,
    /// The repository and run of each review whose checkout, a worktree of
    /// the repository, may exist, which outlives the review's records when
    /// its workspace goes.
    checkouts: Mutex<HashMap<ReviewId, HeldCheckout>>,
    /// Counts the runs that ended, for waits on one.
    ended: watch::Sender<u64>,
    /// One-shot agent runs whose processes may still be running.
    runs: oneshot::Runs,
    /// The answers being made, which removal stops.
    answering: Mutex<HashMap<daemon::AwaitedPost, answer::AnswerRun>>,
    gate: gate::Gatekeeper,
}

impl Reviews {
    #[expect(
        clippy::too_many_arguments,
        reason = "what the reviews share with the daemon's other subsystems"
    )]
    pub fn new(
        store: Store,
        gates: Arc<Gates>,
        slow_record: Arc<SlowRecord>,
        claims: Arc<Claims>,
        forges: Arc<ForgeAccess>,
        operations: Arc<Operations>,
        records: Arc<dyn Records>,
        requests: Arc<dyn Requests>,
        paths: Paths,
        inherited: env::Environment,
        inventories: process::identity::Inventories,
    ) -> Self {
        Self {
            store,
            gates,
            slow_record,
            claims,
            forges,
            operations,
            records,
            requests,
            paths,
            inherited,
            queued: Notify::new(),
            cancels: Mutex::default(),
            slept: Mutex::default(),
            checkouts: Mutex::default(),
            ended: watch::channel(0).0,
            runs: oneshot::Runs::new(inventories),
            answering: Mutex::default(),
            gate: gate::Gatekeeper::default(),
        }
    }

    /// Stop what every one-shot run that has not ended cleanly left, as the
    /// daemon does after aborting them.
    pub async fn stop_runs(&self) {
        self.runs.stop_all().await;
    }

    /// The run directories of one-shot agent runs whose processes may still
    /// run, as their marker names them.
    pub fn unfinished_runs(&self) -> std::collections::HashSet<String> {
        self.runs.unfinished()
    }

    /// Wait until a review's run ends, after subscribing.
    #[cfg(any(test, feature = "test-support"))]
    pub fn ends(&self) -> watch::Receiver<u64> {
        self.ended.subscribe()
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
shoal_core::prepare_test_process!();
