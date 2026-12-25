//! Demos and the viewers of simulator demos, as `docs/design/demos.md`
//! describes them.
use shoal_core::{config, env, paths, process, refusal};
use shoal_daemon_base::{gates::Gates, log};
use shoal_protocol::{model, time};
use shoal_store::Store;
use shoal_terminal as terminal;
use std::sync::Arc;

pub mod daemon;
mod migrations;
mod named;
pub mod records;
mod running;
#[cfg(test)]
mod stand_in;
mod starts;
pub mod stops;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod viewers;

pub use migrations::SCHEMA;
pub use starts::Client;
pub use viewers::connect;

pub struct Demos {
    store: Store,
    paths: paths::Paths,
    inherited: shoal_core::env::Environment,
    gates: Arc<Gates>,
    viewers: viewers::Viewers,
    inventories: process::identity::Inventories,
    start_clock: starts::StartClock,
}

impl Demos {
    pub fn new(
        store: Store,
        (paths, inherited): (paths::Paths, shoal_core::env::Environment),
        gates: Arc<Gates>,
        inventories: process::identity::Inventories,
    ) -> Self {
        Self {
            store,
            paths,
            inherited,
            gates,
            inventories,
            viewers: viewers::Viewers::default(),
            start_clock: starts::StartClock::default(),
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod helper_tests {
    shoal_core::helper_tests!();
}
