//! Reviews, written by a reviewer agent, the user or a space, as
//! `docs/design/reviews.md` describes them.
use shoal_daemon_base::claims::Claims;
use std::sync::Arc;

#[cfg(test)]
use shoal_core::shoal_dirs;
use shoal_core::{config, reviews};
use shoal_daemon_base::{gates::Gates, log};
use shoal_forge_types as forge;
use shoal_git as git;
#[cfg(test)]
use shoal_protocol::time;
use shoal_protocol::{agent, model, validate};
use shoal_store::Store;

#[cfg(test)]
use shoal_core::test_support;

pub mod attestation;
mod code;
pub mod daemon;
mod delivery;
mod head_status;
mod import;
pub mod influences;
mod migrations;
mod publish;
pub mod request;
pub mod required;
mod series;
pub mod stalls;
#[cfg(test)]
mod stand_in;
pub mod store;
pub mod sync;
mod view;
mod writing;
pub mod written;

use daemon::Records;

pub use migrations::SCHEMA;

pub struct Reviews {
    store: Store,
    gates: Arc<Gates>,
    claims: Arc<Claims>,
    records: Arc<dyn Records>,
    /// Held while a publish reads what is published and records it.
    publishing: tokio::sync::Mutex<()>,
    /// When sync last read each PR's forge threads, by the PR's URL.
    forge_reads: std::sync::Mutex<std::collections::HashMap<String, sync::ForgeRead>>,
    /// The login Shoal posted as at sync's last read of each PR's forge
    /// threads, by the PR's URL.
    forge_agents: std::sync::Mutex<std::collections::HashMap<String, String>>,
    /// Held while a sync pass reads and carries.
    syncing: tokio::sync::Mutex<()>,
    attested: required::Attested,
}

impl Reviews {
    pub fn new(
        store: Store,
        gates: Arc<Gates>,
        claims: Arc<Claims>,
        records: Arc<dyn Records>,
    ) -> Self {
        Self {
            store,
            gates,
            claims,
            records,
            publishing: tokio::sync::Mutex::default(),
            forge_reads: Default::default(),
            forge_agents: Default::default(),
            syncing: tokio::sync::Mutex::default(),
            attested: Default::default(),
        }
    }
}

#[cfg(test)]
shoal_core::prepare_test_process!();
