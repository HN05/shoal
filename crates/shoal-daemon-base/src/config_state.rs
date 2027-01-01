use std::sync::{
    Arc, Mutex as StdMutex, MutexGuard as StdMutexGuard, PoisonError,
    atomic::{AtomicU64, Ordering},
};

use tokio::sync::{Mutex, MutexGuard, watch};

mod diagnostics;

use crate::config::Config;
use shoal_core::config::values::Values;

pub struct ConfigState {
    config: watch::Sender<Arc<Config>>,
    reload: Mutex<()>,
    reported_config: diagnostics::Reported,
    generation: AtomicU64,
    disk_recovered_in: StdMutex<Option<u64>>,
    values: Arc<Values>,
}

impl ConfigState {
    pub fn new(config: Config, inherited: shoal_core::env::Environment) -> Self {
        Self {
            config: watch::channel(Arc::new(config)).0,
            reload: Mutex::new(()),
            reported_config: Default::default(),
            generation: AtomicU64::new(0),
            disk_recovered_in: StdMutex::new(None),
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

    pub fn values(&self) -> &Arc<Values> {
        &self.values
    }

    pub fn inherited(&self) -> &shoal_core::env::Environment {
        self.values.inherited()
    }

    /// Take one snapshot per operation so a concurrent reload cannot mix two
    /// versions.
    pub fn current(&self) -> Arc<Config> {
        self.config.borrow().clone()
    }

    pub fn watch(&self) -> watch::Receiver<Arc<Config>> {
        self.config.subscribe()
    }

    pub fn publish(&self, config: Config) {
        self.config.send_replace(Arc::new(config));
        // After the swap: a reader that sees the new generation sees this config.
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub async fn lock_reload(&self) -> MutexGuard<'_, ()> {
        self.reload.lock().await
    }

    /// Read it before the config a reading uses, so a reload in between makes
    /// the reading stale.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub fn publish_disk_reading(&self, recovered_in: Option<u64>) {
        *self.disk_recovery() = recovered_in;
    }

    pub fn disk_space_recovered(&self) -> bool {
        *self.disk_recovery() == Some(self.generation())
    }

    fn disk_recovery(&self) -> StdMutexGuard<'_, Option<u64>> {
        (self.disk_recovered_in.lock()).unwrap_or_else(PoisonError::into_inner)
    }
}
