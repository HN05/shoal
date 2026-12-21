use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use shoal_daemon_base::claims::Claim;
use tokio::sync::{OwnedRwLockReadGuard, RwLock};

#[must_use = "the step holds the move only until it drops"]
pub enum MoveStep {
    Worker(OwnedRwLockReadGuard<()>),
    Claimed(Claim),
}

#[derive(Default)]
pub struct WorkerSteps(Mutex<HashMap<String, Arc<RwLock<()>>>>);

impl WorkerSteps {
    /// The caller checks that the worker still runs once it holds the step: a
    /// step that waited for a drain finds it ended.
    pub(crate) async fn enter(&self, worker: &str) -> OwnedRwLockReadGuard<()> {
        let lock = self.lock().entry(worker.to_owned()).or_default().clone();
        lock.read_owned().await
    }

    pub(crate) async fn drained(&self, worker: &str) {
        let lock = self.lock().entry(worker.to_owned()).or_default().clone();
        drop(lock.write().await);
        self.lock().remove(worker);
    }

    /// Only `drained` forgets a worker whose steps still run or wait, once they
    /// ended.
    pub(crate) fn forget_unheld(&self, worker: &str) {
        let mut steps = self.lock();
        // Each step, and each wait for one or for the drain, holds the lock.
        if steps
            .get(worker)
            .is_some_and(|lock| Arc::strong_count(lock) == 1)
        {
            steps.remove(worker);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<RwLock<()>>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests;
