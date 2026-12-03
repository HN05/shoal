//! The steps of a move the daemon takes for its worker, which keep the
//! worker's claim held until they end, even when the worker goes first.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use shoal_daemon_base::claims::Claim;
use tokio::sync::{OwnedRwLockReadGuard, RwLock};

/// What holds a move for one step the daemon takes, until it drops.
#[must_use = "the step holds the move only until it drops"]
pub enum MoveStep {
    /// A step of a worker, whose claim stays held until the step ends.
    Worker(OwnedRwLockReadGuard<()>),
    /// A claim of the move's step that the daemon took for the step.
    Claimed(Claim),
}

/// The steps each move worker asks for, by the worker's operation ID.
#[derive(Default)]
pub struct WorkerSteps(Mutex<HashMap<String, Arc<RwLock<()>>>>);

impl WorkerSteps {
    /// A step of `worker`, which [`Self::drained`] waits for. The caller
    /// checks that the worker still runs once it holds the step: a step
    /// that waited for a drain finds it ended.
    pub(crate) async fn enter(&self, worker: &str) -> OwnedRwLockReadGuard<()> {
        let lock = self.lock().entry(worker.to_owned()).or_default().clone();
        lock.read_owned().await
    }

    /// Once each step of `worker`, which ended, has ended too.
    pub(crate) async fn drained(&self, worker: &str) {
        let lock = self.lock().entry(worker.to_owned()).or_default().clone();
        drop(lock.write().await);
        self.lock().remove(worker);
    }

    /// Forgets `worker`, which no longer runs, unless a step of it still
    /// runs or waits, or [`Self::drained`] waits for its steps: only
    /// `drained` forgets those, once they ended.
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
