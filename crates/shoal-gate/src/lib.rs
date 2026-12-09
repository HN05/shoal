//! The gate agent, which decides the approval requests a permission of
//! `gate` governs, in one-shot runs of an AI tool, as
//! `docs/design/gate.md` describes it.
use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_daemon_base::operations::Operations;
use shoal_daemon_base::slow_record::SlowRecord;
use std::sync::Arc;

use shoal_core::{ai, config, env, process, reviews, shoal_dirs};
use shoal_daemon_base::log;
use shoal_forge_types as forge;
use shoal_git as git;
use shoal_protocol::{agent, model, paths::Paths};
use shoal_store::Store;

#[cfg(test)]
use shoal_core::test_support;

mod context;
pub mod daemon;
mod leftovers;
mod migrations;
mod oneshot;
mod outcome;
mod prompt;
mod requests;
mod run;
mod scope;
#[cfg(test)]
mod stand_in;
mod store;
mod subject;
mod verdict;

use daemon::Requests;
use requests::Gatekeeper;

pub use migrations::SCHEMA;
pub use requests::run;

pub struct Gate {
    store: Store,
    /// The slow units of work the daemon keeps, which the gate's units
    /// join.
    slow_record: Arc<SlowRecord>,
    claims: Arc<Claims>,
    forges: Arc<ForgeAccess>,
    operations: Arc<Operations>,
    requests: Arc<dyn Requests>,
    /// The daemon's paths: the home directory an agent's launch
    /// environment is laid over, and the state directory a run's `shoal`
    /// commands reach the daemon through.
    paths: Paths,
    /// The environment the daemon inherited, whose Shoal variables and
    /// secrets one-shot runs leave out.
    inherited: env::Environment,
    /// One-shot agent runs whose processes may still be running.
    runs: oneshot::Runs,
    keeper: Gatekeeper,
}

impl Gate {
    #[expect(
        clippy::too_many_arguments,
        reason = "what the gate shares with the daemon's other subsystems"
    )]
    pub fn new(
        store: Store,
        slow_record: Arc<SlowRecord>,
        claims: Arc<Claims>,
        forges: Arc<ForgeAccess>,
        operations: Arc<Operations>,
        requests: Arc<dyn Requests>,
        paths: Paths,
        inherited: env::Environment,
        inventories: process::identity::Inventories,
    ) -> Self {
        Self {
            store,
            slow_record,
            claims,
            forges,
            operations,
            requests,
            paths,
            inherited,
            runs: oneshot::Runs::new(inventories),
            keeper: Gatekeeper::default(),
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
}

#[cfg(test)]
shoal_core::prepare_test_process!();
