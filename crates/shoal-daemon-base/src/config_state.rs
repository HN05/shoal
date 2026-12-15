//! The global config the daemon runs under, how it reads its values, and
//! readings that hold only under the config they were taken with.
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

use tokio::sync::{Mutex, MutexGuard, watch};

mod diagnostics;

use crate::config::Config;
use shoal_core::config::values::Values;

pub struct ConfigState {
    /// The global file as last loaded; a reload replaces it for later reads
    /// and wakes subscribers.
    config: watch::Sender<Arc<Config>>,
    reload: Mutex<()>,
    reported_config: diagnostics::Reported,
    /// Counts published configurations, so a reading taken under an earlier
    /// one cannot pass for a current one.
    generation: AtomicU64,
    /// One more than the generation under which the disk monitor's latest
    /// reading found the cleanup threshold free on every filesystem, so
    /// restored agents can write; zero for none.
    disk_recovered_in: AtomicU64,
    /// How the daemon reads settings' values, which keeps what other
    /// machines last printed across reloads.
    values: Arc<Values>,
}

impl ConfigState {
    /// The state of `config`, whose values name variables of `inherited`,
    /// the daemon's environment.
    pub fn new(config: Config, inherited: shoal_core::env::Environment) -> Self {
        Self {
            config: watch::channel(Arc::new(config)).0,
            reload: Mutex::new(()),
            reported_config: Default::default(),
            generation: AtomicU64::new(0),
            disk_recovered_in: AtomicU64::new(0),
            values: Arc::new(Values::new(inherited)),
        }
    }

    pub fn new_config_diagnostics(
        &self,
        files: impl IntoIterator<Item = std::path::PathBuf>,
        diagnostics: &[shoal_core::config::recovery::Diagnostic],
    ) -> Vec<shoal_core::config::recovery::Diagnostic> {
        self.reported_config.changed(files, diagnostics)
    }

    pub fn new_file_diagnostics(
        &self,
        directories: impl IntoIterator<Item = std::path::PathBuf>,
        diagnostics: &[shoal_core::config::recovery::Diagnostic],
    ) -> Vec<shoal_core::config::recovery::Diagnostic> {
        self.reported_config.changed_files(directories, diagnostics)
    }

    /// How the daemon reads settings' values.
    pub fn values(&self) -> &Arc<Values> {
        &self.values
    }

    /// The environment the daemon inherited.
    pub fn inherited(&self) -> &shoal_core::env::Environment {
        self.values.inherited()
    }

    /// The config as last loaded. Take one snapshot per operation so a
    /// concurrent reload cannot mix two versions.
    pub fn current(&self) -> Arc<Config> {
        self.config.borrow().clone()
    }

    /// Observe reloads, for waits that a policy change must end.
    pub fn watch(&self) -> watch::Receiver<Arc<Config>> {
        self.config.subscribe()
    }

    /// Make `config` the one later operations read.
    pub fn publish(&self, config: Config) {
        self.config.send_replace(Arc::new(config));
        // After the swap: a reader that sees the new generation sees this config.
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Order reloads so the last file read is the one published.
    pub async fn lock_reload(&self) -> MutexGuard<'_, ()> {
        self.reload.lock().await
    }

    /// The generation of the current config. Read it before the config a
    /// reading uses, so a reload in between makes the reading stale.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Record the generation under which a reading found the cleanup
    /// threshold free everywhere, or that the latest one did not.
    pub fn publish_disk_reading(&self, recovered_in: Option<u64>) {
        let encoded = recovered_in.map_or(0, |generation| generation + 1);
        self.disk_recovered_in.store(encoded, Ordering::SeqCst);
    }

    /// Whether the latest reading found the cleanup threshold free everywhere
    /// under the current config; a reload waits for a new reading.
    pub fn disk_space_recovered(&self) -> bool {
        self.disk_recovered_in.load(Ordering::SeqCst) == self.generation() + 1
    }
}
