use std::future::Future;
use std::time::Duration;

use shoal_store::watches::{Changes, Watch};
use tokio::sync::watch;
use tokio::time::{Instant, sleep_until};

/// Bounds how long work waits when nothing it reads announces a change, such
/// as a freed memory reading, a starting entry's grace period or free disk.
pub(crate) const SWEEP_INTERVAL: Duration = Duration::from_secs(15);

/// What the next dispatcher pass reconsiders: admission, and the waiting
/// preparations `preparations` names.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Work {
    pub admission: bool,
    pub preparations: Option<Changes>,
}

impl Work {
    pub fn everything() -> Self {
        Self {
            admission: true,
            preparations: Some(Changes::Rebuild),
        }
    }

    fn is_everything(&self) -> bool {
        self.admission && self.preparations == Some(Changes::Rebuild)
    }

    fn admission() -> Self {
        Self {
            admission: true,
            preparations: None,
        }
    }

    fn preparations(changes: Changes) -> Self {
        Self {
            admission: false,
            preparations: Some(changes),
        }
    }

    fn and(self, other: Self) -> Self {
        let preparations = match (self.preparations, other.preparations) {
            (Some(first), Some(second)) => Some(first.and(second)),
            (first, second) => first.or(second),
        };
        Self {
            admission: self.admission || other.admission,
            preparations,
        }
    }
}

/// What wakes the dispatcher: changes to the records admission and the
/// waiting preparations read, a config reload, published healthy readings,
/// the queue's own wake and the sweep.
pub(crate) struct Wakes<C> {
    admission: Watch,
    preparations: Watch,
    config: watch::Receiver<C>,
    recovered: watch::Receiver<Option<u64>>,
    sweep: Instant,
}

impl<C> Wakes<C> {
    pub fn new(
        (admission, preparations): (Watch, Watch),
        mut config: watch::Receiver<C>,
        mut recovered: watch::Receiver<Option<u64>>,
    ) -> Self {
        config.borrow_and_update();
        recovered.borrow_and_update();
        Self {
            admission,
            preparations,
            config,
            recovered,
            sweep: Instant::now() + SWEEP_INTERVAL,
        }
    }

    /// Wait for work, then take whatever else arrived with it. `woken`
    /// resolves on the queue's own wake.
    pub async fn next(&mut self, woken: impl Future<Output = ()>) -> Work {
        let first = tokio::select! {
            _ = self.admission.changed() => Work::admission(),
            changes = self.preparations.changed() => Work::preparations(changes),
            _ = self.config.changed() => Work::everything(),
            _ = self.recovered.changed() => Work::everything(),
            () = woken => Work::everything(),
            () = sleep_until(self.sweep) => Work::everything(),
        };
        let work = first.and(self.pending());
        if work.is_everything() {
            self.sweep = Instant::now() + SWEEP_INTERVAL;
        }
        work
    }

    /// The changes that arrived without waiting for more.
    fn pending(&mut self) -> Work {
        Work {
            admission: self.admission.drain().is_some(),
            preparations: self.preparations.drain(),
        }
    }
}

#[cfg(test)]
mod tests;
