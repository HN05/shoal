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
pub mod influences;
mod migrations;
mod post;
pub mod request;
pub mod required;
mod series;
#[cfg(test)]
mod stand_in;
pub mod store;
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
        }
    }
}

#[cfg(test)]
shoal_core::prepare_test_process!();
