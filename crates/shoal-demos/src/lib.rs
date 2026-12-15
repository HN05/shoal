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
pub mod records;
mod running;
mod screen;
#[cfg(test)]
mod stand_in;
mod starts;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
pub mod viewers;

pub use migrations::SCHEMA;
pub use starts::Client;
pub use viewers::connect;

pub struct Demos {
    store: Store,
    paths: paths::Paths,
    /// The environment the daemon inherited, which the processes demos
    /// start leave behind.
    inherited: shoal_core::env::Environment,
    /// The operations a start's steps that change something hold, which
    /// its waits release.
    gates: Arc<Gates>,
    /// The locks of demos' viewers.
    viewers: viewers::Viewers,
    /// What the inventories of this user's processes remember.
    inventories: process::identity::Inventories,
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
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod helper_tests {
    shoal_core::helper_tests!();
}
