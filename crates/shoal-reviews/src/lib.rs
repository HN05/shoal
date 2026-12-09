//! Reviews, written by a reviewer agent, the user or a space, and the gate
//! agent, as `docs/design/reviews.md` describes them.
use shoal_daemon_base::claims::Claims;
use shoal_daemon_base::forge_access::ForgeAccess;
use shoal_daemon_base::operations::Operations;
use shoal_daemon_base::slow_record::SlowRecord;
use std::sync::Arc;

use shoal_core::{ai, config, env, process, reviews, shoal_dirs};
use shoal_daemon_base::{gates::Gates, log};
use shoal_forge_types as forge;
use shoal_git as git;
#[cfg(test)]
use shoal_protocol::time;
use shoal_protocol::{agent, model, paths::Paths, validate};
use shoal_store::Store;

#[cfg(test)]
use shoal_core::test_support;

mod code;
pub mod daemon;
mod delivery;
pub mod gate;
mod migrations;
pub mod oneshot;
mod post;
pub mod request;
pub mod required;
mod scope;
#[cfg(test)]
mod stand_in;
pub mod store;
mod view;
mod writing;
pub mod written;

use daemon::{Records, Requests};

pub use migrations::SCHEMA;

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
    /// One-shot agent runs whose processes may still be running.
    runs: oneshot::Runs,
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
            runs: oneshot::Runs::new(inventories),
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
}

#[cfg(test)]
shoal_core::prepare_test_process!();
