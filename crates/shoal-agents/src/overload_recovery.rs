//! Each stop, reload or unsafe reading starts a new epoch, so readings taken
//! before it no longer admit a restore. Demos that protection restarted wait
//! for such readings too, since a demo's wrapper runs it again at once.
use shoal_ids::execution_ids::ExecutionId;
use std::{
    collections::HashSet,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use tokio::sync::watch;

#[derive(Default)]
pub struct OverloadRecovery {
    ready: watch::Sender<Option<u64>>,
    epoch: AtomicU64,
    restarted_demos: Mutex<HashSet<ExecutionId>>,
}

impl OverloadRecovery {
    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    pub fn reset(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
        self.ready.send_replace(None);
    }

    pub fn publish(&self, ready: Option<u64>) {
        if ready.is_some_and(|ready| ready == self.epoch()) {
            self.restarted_demos().clear();
        }
        self.ready.send_replace(ready);
    }

    pub fn demo_restarted(&self, execution: &ExecutionId) {
        self.restarted_demos().insert(execution.clone());
    }

    pub fn restarted_demo(&self, execution: &ExecutionId) -> bool {
        self.restarted_demos().contains(execution)
    }

    fn restarted_demos(&self) -> std::sync::MutexGuard<'_, HashSet<ExecutionId>> {
        self.restarted_demos
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn watch(&self) -> watch::Receiver<Option<u64>> {
        self.ready.subscribe()
    }

    pub fn published(&self) -> Option<u64> {
        let epoch = self.epoch();
        (*self.ready.borrow() == Some(epoch)).then_some(epoch)
    }

    /// Returns the epoch a restore admitted on the interval holds, `None` when
    /// a stop, reload or unsafe reading advanced the epoch first.
    pub fn consume(&self, epoch: u64) -> Option<u64> {
        self.epoch
            .compare_exchange(epoch, epoch + 1, Ordering::SeqCst, Ordering::SeqCst)
            .ok()?;
        self.ready.send_replace(None);
        Some(epoch + 1)
    }
}
